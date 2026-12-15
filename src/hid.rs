//! Minimal Windows HID access: enumerate interfaces and exchange feature reports.
//! Handles are opened with zero access rights (works on mouse collections that
//! Windows holds exclusively) and all I/O is overlapped with a hard timeout so a
//! stalled receiver can never hang the app.

use std::ptr::{null, null_mut};
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::HumanInterfaceDevice::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::IO::*;

const IOCTL_HID_SET_FEATURE: u32 = 0x000B_0191;
const IOCTL_HID_GET_FEATURE: u32 = 0x000B_0192;

#[derive(Clone, Debug)]
pub struct HidInfo {
    pub path: String,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub feature_len: u16,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// All present HID interface paths whose path contains `filter` (lower-case).
pub fn interface_paths(filter: &str) -> Vec<String> {
    unsafe {
        let mut guid: GUID = std::mem::zeroed();
        HidD_GetHidGuid(&mut guid);
        let mut len: u32 = 0;
        if CM_Get_Device_Interface_List_SizeW(&mut len, &guid, null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT)
            != CR_SUCCESS
            || len <= 1
        {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_Interface_ListW(&guid, null(), buf.as_mut_ptr(), len, CM_GET_DEVICE_INTERFACE_LIST_PRESENT)
            != CR_SUCCESS
        {
            return Vec::new();
        }
        buf.split(|&c| c == 0)
            .filter(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .filter(|p| p.to_ascii_lowercase().contains(filter))
            .collect()
    }
}

fn parse_pid(path: &str) -> u16 {
    let l = path.to_ascii_lowercase();
    l.find("pid_")
        .and_then(|i| u16::from_str_radix(l.get(i + 4..i + 8)?, 16).ok())
        .unwrap_or(0)
}

pub struct Hid {
    handle: HANDLE,
    event: HANDLE,
}

unsafe impl Send for Hid {}

impl Drop for Hid {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.handle);
            CloseHandle(self.event);
        }
    }
}

impl Hid {
    pub fn open(path: &str) -> Option<Hid> {
        unsafe {
            let w = wide(path);
            let h = CreateFileW(
                w.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            );
            if h == INVALID_HANDLE_VALUE {
                return None;
            }
            let ev = CreateEventW(null(), 1, 0, null());
            if ev.is_null() {
                CloseHandle(h);
                return None;
            }
            Some(Hid { handle: h, event: ev })
        }
    }

    pub fn info(&self, path: &str) -> Option<HidInfo> {
        unsafe {
            let mut pp: PHIDP_PREPARSED_DATA = 0;
            if HidD_GetPreparsedData(self.handle, &mut pp) == 0 {
                return None;
            }
            let mut caps: HIDP_CAPS = std::mem::zeroed();
            let st = HidP_GetCaps(pp, &mut caps);
            HidD_FreePreparsedData(pp);
            if st != HIDP_STATUS_SUCCESS {
                return None;
            }
            Some(HidInfo {
                path: path.to_string(),
                pid: parse_pid(path),
                usage_page: caps.UsagePage,
                usage: caps.Usage,
                feature_len: caps.FeatureReportByteLength,
            })
        }
    }

    fn ioctl(&self, code: u32, buf: &mut [u8], timeout_ms: u32) -> bool {
        unsafe {
            let mut ov: OVERLAPPED = std::mem::zeroed();
            ov.hEvent = self.event;
            ResetEvent(self.event);
            let mut got = 0u32;
            let ok = DeviceIoControl(
                self.handle,
                code,
                buf.as_ptr() as _,
                buf.len() as u32,
                buf.as_mut_ptr() as _,
                buf.len() as u32,
                &mut got,
                &mut ov,
            );
            if ok == 0 {
                if GetLastError() != ERROR_IO_PENDING {
                    return false;
                }
                if WaitForSingleObject(self.event, timeout_ms) != WAIT_OBJECT_0 {
                    CancelIoEx(self.handle, &ov);
                    GetOverlappedResult(self.handle, &ov, &mut got, 1);
                    return false;
                }
            }
            GetOverlappedResult(self.handle, &ov, &mut got, 0) != 0
        }
    }

    pub fn set_feature(&self, buf: &mut [u8]) -> bool {
        self.ioctl(IOCTL_HID_SET_FEATURE, buf, 1500)
    }

    pub fn get_feature(&self, buf: &mut [u8]) -> bool {
        self.ioctl(IOCTL_HID_GET_FEATURE, buf, 1500)
    }
}
