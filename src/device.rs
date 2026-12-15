//! High-level Viper Ultimate / Mouse Dock commands.

use crate::hid::{interface_paths, Hid};
use crate::protocol::*;

pub const PID_VIPER_WIRED: u16 = 0x007A;
pub const PID_VIPER_WIRELESS: u16 = 0x007B;
pub const PID_MOUSE_DOCK: u16 = 0x007E;

const TID_MISC: u8 = 0xFF;
const TID_LED: u8 = 0x3F;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Off,
    Static([u8; 3]),
    Spectrum,
    Breathing([u8; 3]),
    Other(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lighting {
    pub effect: Effect,
    /// Raw 0..=255.
    pub brightness: u8,
}

/// Sensitivity stages (the DPI button under the mouse cycles through them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DpiStages {
    /// Index of the active stage.
    pub active: usize,
    pub count: usize,
    pub dpi: [u16; 5],
}

pub const DPI_MIN: u16 = 100;
pub const DPI_MAX: u16 = 20000;
pub const POLL_RATES: [u16; 3] = [125, 500, 1000];

pub struct Device {
    hid: Hid,
    pub pid: u16,
    pub led: u8,
    /// Transaction id that works for DPI / polling commands (0xFF or 0x3F).
    perf_tid: std::cell::Cell<u8>,
}

impl Device {
    /// Open the Razer control collection (Generic Desktop / Mouse, 91-byte
    /// feature report on interface 0) for the given product id.
    pub fn open(pid: u16) -> Option<Device> {
        let filter = format!("vid_1532&pid_{pid:04x}&mi_00");
        for path in interface_paths(&filter) {
            let Some(hid) = Hid::open(&path) else { continue };
            let Some(info) = hid.info(&path) else { continue };
            if info.usage_page == 1 && info.usage == 2 && info.feature_len as usize == REPORT_LEN {
                // The dock exposes its lighting on BACKLIGHT_LED (0x05), the
                // mouse on LOGO_LED (0x04). Verified against real hardware.
                let led = if pid == PID_MOUSE_DOCK { 0x05 } else { LED_LOGO };
                return Some(Device { hid, pid, led, perf_tid: std::cell::Cell::new(TID_MISC) });
            }
        }
        None
    }

    fn cmd(&self, tid: u8, class: u8, id: u8, args: &[u8], size: u8) -> Result<[u8; 80], Error> {
        transact(&self.hid, tid, class, id, args, size)
    }

    /// DPI and polling commands: firmwares differ in which transaction id they
    /// accept, so if one is rejected try the other and remember what worked.
    fn perf_cmd(&self, class: u8, id: u8, args: &[u8], size: u8) -> Result<[u8; 80], Error> {
        let first = self.perf_tid.get();
        match self.cmd(first, class, id, args, size) {
            Err(Error::Failed | Error::Unsupported | Error::Garbled) => {
                let other = if first == TID_MISC { TID_LED } else { TID_MISC };
                let r = self.cmd(other, class, id, args, size)?;
                self.perf_tid.set(other);
                Ok(r)
            }
            r => r,
        }
    }

    pub fn firmware(&self) -> Result<(u8, u8), Error> {
        let a = self.cmd(TID_MISC, 0x00, 0x81, &[], 2)?;
        Ok((a[0], a[1]))
    }

    /// (percent 0..=100, charging)
    pub fn battery(&self) -> Result<(u8, bool), Error> {
        let b = self.cmd(TID_MISC, 0x07, 0x80, &[], 2)?;
        let c = self.cmd(TID_MISC, 0x07, 0x84, &[], 2)?;
        Ok((raw_to_pct(b[1]), c[1] != 0))
    }

    /// Seconds of inactivity before the mouse goes to sleep.
    pub fn idle_time(&self) -> Result<u16, Error> {
        let a = self.cmd(TID_MISC, 0x07, 0x83, &[], 2)?;
        Ok(u16::from_be_bytes([a[0], a[1]]))
    }

    pub fn set_idle_time(&self, secs: u16) -> Result<(), Error> {
        let [hi, lo] = secs.clamp(60, 900).to_be_bytes();
        self.cmd(TID_MISC, 0x07, 0x03, &[hi, lo], 2)?;
        Ok(())
    }

    pub fn lighting(&self) -> Result<Lighting, Error> {
        let e = self.cmd(TID_LED, 0x0F, 0x82, &[VARSTORE, self.led], 0x0C)?;
        let b = self.cmd(TID_LED, 0x0F, 0x84, &[VARSTORE, self.led], 3)?;
        let rgb = [e[6], e[7], e[8]];
        let effect = match e[2] {
            0 => Effect::Off,
            1 => Effect::Static(rgb),
            2 => Effect::Breathing(rgb),
            3 => Effect::Spectrum,
            n => Effect::Other(n),
        };
        Ok(Lighting { effect, brightness: b[2] })
    }

    pub fn set_effect(&self, effect: Effect, store: u8) -> Result<(), Error> {
        let led = self.led;
        match effect {
            Effect::Off => self.cmd(TID_LED, 0x0F, 0x02, &[store, led, 0, 0, 0, 0], 6)?,
            Effect::Spectrum => self.cmd(TID_LED, 0x0F, 0x02, &[store, led, 3, 0, 0, 0], 6)?,
            Effect::Static([r, g, b]) => {
                self.cmd(TID_LED, 0x0F, 0x02, &[store, led, 1, 0, 0, 1, r, g, b], 9)?
            }
            Effect::Breathing([r, g, b]) => {
                self.cmd(TID_LED, 0x0F, 0x02, &[store, led, 2, 1, 0, 1, r, g, b], 9)?
            }
            Effect::Other(_) => return Ok(()),
        };
        Ok(())
    }

    pub fn set_brightness(&self, raw: u8, store: u8) -> Result<(), Error> {
        self.cmd(TID_LED, 0x0F, 0x04, &[store, self.led, raw], 3)?;
        Ok(())
    }
}

impl Device {
    pub fn dpi_stages(&self) -> Result<DpiStages, Error> {
        let a = self.perf_cmd(0x04, 0x86, &[VARSTORE], 0x26)?;
        let count = (a[2] as usize).clamp(1, 5);
        let mut st = DpiStages { active: 0, count, dpi: [800; 5] };
        for i in 0..count {
            let o = 3 + 7 * i;
            st.dpi[i] = u16::from_be_bytes([a[o + 1], a[o + 2]]).clamp(DPI_MIN, DPI_MAX);
            if a[o] == a[1] {
                st.active = i;
            }
        }
        Ok(st)
    }

    /// Writes all stages (saved on the mouse) and switches to the active one.
    pub fn set_dpi_stages(&self, st: &DpiStages) -> Result<(), Error> {
        let n = st.count.clamp(1, 5);
        let mut args = vec![VARSTORE, (st.active.min(n - 1) + 1) as u8, n as u8];
        for i in 0..n {
            let [hi, lo] = st.dpi[i].clamp(DPI_MIN, DPI_MAX).to_be_bytes();
            args.extend_from_slice(&[i as u8 + 1, hi, lo, hi, lo, 0, 0]);
        }
        self.perf_cmd(0x04, 0x06, &args, 0x26)?;
        let [hi, lo] = st.dpi[st.active.min(n - 1)].to_be_bytes();
        self.perf_cmd(0x04, 0x05, &[VARSTORE, hi, lo, hi, lo, 0, 0], 7)?;
        Ok(())
    }

    /// Report rate in Hz.
    pub fn polling_rate(&self) -> Result<u16, Error> {
        let a = self.perf_cmd(0x00, 0x85, &[], 1)?;
        Ok(match a[0] {
            0x01 => 1000,
            0x02 => 500,
            0x08 => 125,
            _ => 0,
        })
    }

    pub fn set_polling_rate(&self, hz: u16) -> Result<(), Error> {
        let code = match hz {
            0..=125 => 0x08,
            126..=500 => 0x02,
            _ => 0x01,
        };
        self.perf_cmd(0x00, 0x05, &[code], 1)?;
        Ok(())
    }
}

pub fn raw_to_pct(raw: u8) -> u8 {
    ((raw as u16 * 100 + 127) / 255) as u8
}

pub fn pct_to_raw(p: u8) -> u8 {
    ((p.min(100) as u16 * 255 + 50) / 100) as u8
}
