//! Razer 90-byte control report (OpenRazer `struct razer_report`), sent as a
//! 91-byte HID feature report (byte 0 = report id 0).
//!
//! | off | field              |
//! |-----|--------------------|
//! | 1   | status             |
//! | 2   | transaction id     |
//! | 3-4 | remaining packets  |
//! | 5   | protocol type      |
//! | 6   | data size          |
//! | 7   | command class      |
//! | 8   | command id         |
//! | 9.. | arguments (80)     |
//! | 89  | crc = xor(3..89)   |

use crate::hid::Hid;
use std::thread::sleep;
use std::time::Duration;

pub const REPORT_LEN: usize = 91;

pub const ST_BUSY: u8 = 1;
pub const ST_OK: u8 = 2;
pub const ST_FAIL: u8 = 3;
pub const ST_TIMEOUT: u8 = 4;
pub const ST_UNSUPPORTED: u8 = 5;

/// Persist the setting in the device's onboard memory.
pub const VARSTORE: u8 = 0x01;
/// Apply only until the device powers off.
pub const NOSTORE: u8 = 0x00;

pub const LED_ZERO: u8 = 0x00; // dock
pub const LED_LOGO: u8 = 0x04; // mouse logo

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Io,          // HID transport failure (unplugged, access denied, stalled)
    Busy,        // device kept answering "busy"
    Failed,      // device rejected the command
    NoResponse,  // receiver could not reach the mouse (asleep / off / out of range)
    Unsupported, // command not supported by this device
    Garbled,     // reply did not match the request
}

pub fn build(tid: u8, class: u8, cmd: u8, args: &[u8], size: u8) -> [u8; REPORT_LEN] {
    let mut b = [0u8; REPORT_LEN];
    b[2] = tid;
    b[6] = size;
    b[7] = class;
    b[8] = cmd;
    b[9..9 + args.len()].copy_from_slice(args);
    b[89] = b[3..89].iter().fold(0, |a, x| a ^ x);
    b
}

/// Send a command and return the 80 argument bytes of the reply.
pub fn transact(dev: &Hid, tid: u8, class: u8, cmd: u8, args: &[u8], size: u8) -> Result<[u8; 80], Error> {
    let req = build(tid, class, cmd, args, size);
    let mut out = req;
    if !dev.set_feature(&mut out) {
        return Err(Error::Io);
    }
    // Wireless round trip through the receiver takes ~30-60 ms; poll quickly
    // first and back off while the device reports busy.
    let waits = [8u64, 25, 40, 60, 80, 120, 160, 200];
    for w in waits {
        sleep(Duration::from_millis(w));
        let mut rsp = [0u8; REPORT_LEN];
        if !dev.get_feature(&mut rsp) {
            return Err(Error::Io);
        }
        match rsp[1] {
            ST_BUSY | 0 => continue,
            ST_OK => {
                if rsp[7] != class || rsp[8] != cmd {
                    return Err(Error::Garbled);
                }
                let mut a = [0u8; 80];
                a.copy_from_slice(&rsp[9..89]);
                return Ok(a);
            }
            ST_FAIL => return Err(Error::Failed),
            ST_TIMEOUT => return Err(Error::NoResponse),
            ST_UNSUPPORTED => return Err(Error::Unsupported),
            _ => return Err(Error::Garbled),
        }
    }
    Err(Error::Busy)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn battery_packet() {
        let b = build(0xFF, 0x07, 0x80, &[], 2);
        assert_eq!(&b[1..9], &[0, 0xFF, 0, 0, 0, 2, 7, 0x80]);
        assert_eq!(b[89], 2 ^ 7 ^ 0x80);
    }
}
