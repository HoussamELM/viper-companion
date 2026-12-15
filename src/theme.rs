//! Windows 11 (Fluent) design tokens for light and dark mode, plus the user's
//! accent colour. Follows the system setting live.

use crate::gfx::wide;
use windows_sys::Win32::System::Registry::*;

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const ACCENT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";

fn reg(key: &str, name: &str, buf: &mut [u8]) -> Option<usize> {
    unsafe {
        let k = wide(key);
        let n = wide(name);
        let mut sz = buf.len() as u32;
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            k.as_ptr(),
            n.as_ptr(),
            RRF_RT_REG_DWORD | RRF_RT_REG_BINARY,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as _,
            &mut sz,
        );
        (r == 0).then_some(sz as usize)
    }
}

fn reg_dword(key: &str, name: &str) -> Option<u32> {
    let mut b = [0u8; 4];
    reg(key, name, &mut b).map(|_| u32::from_le_bytes(b))
}

pub fn apps_dark() -> bool {
    reg_dword(PERSONALIZE, "AppsUseLightTheme") == Some(0)
}

pub fn taskbar_light() -> bool {
    reg_dword(PERSONALIZE, "SystemUsesLightTheme") == Some(1)
}

/// The Windows accent shade used for controls: AccentLight2 in dark mode and
/// AccentDark1 in light mode, exactly like built-in Windows 11 controls.
fn system_accent(dark: bool) -> Option<u32> {
    let mut p = [0u8; 32];
    if reg(ACCENT, "AccentPalette", &mut p)? < 32 {
        return None;
    }
    let i = if dark { 1 } else { 4 } * 4;
    Some(0xFF00_0000 | (p[i] as u32) << 16 | (p[i + 1] as u32) << 8 | p[i + 2] as u32)
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    /// Window background. Transparent when the acrylic backdrop is active.
    pub bg: u32,
    pub card: u32,
    pub card_stroke: u32,
    pub control: u32,
    pub control_hover: u32,
    pub control_stroke: u32,
    pub strong_stroke: u32,
    pub raised: u32,
    pub text: u32,
    pub sub: u32,
    pub faint: u32,
    pub disabled: u32,
    pub accent: u32,
    pub on_accent: u32,
    pub success: u32,
    pub caution: u32,
    pub critical: u32,
    pub divider: u32,
}

pub const RAZER_DARK: u32 = 0xFF_44D62C;
pub const RAZER_LIGHT: u32 = 0xFF_1A8C0D;

impl Theme {
    pub fn new(dark: bool, backdrop: bool, razer_accent: bool) -> Theme {
        let accent = if razer_accent {
            if dark { RAZER_DARK } else { RAZER_LIGHT }
        } else {
            system_accent(dark).unwrap_or(if dark { 0xFF_60CDFF } else { 0xFF_005FB8 })
        };
        if dark {
            Theme {
                dark,
                bg: if backdrop { 0x00_000000 } else { 0xFF_2B2B2B },
                card: 0x0D_FFFFFF,
                card_stroke: 0x12_FFFFFF,
                control: 0x0F_FFFFFF,
                control_hover: 0x15_FFFFFF,
                control_stroke: 0x12_FFFFFF,
                strong_stroke: 0x8B_FFFFFF,
                raised: 0xFF_454545,
                text: 0xFF_FFFFFF,
                sub: 0xC5_FFFFFF,
                faint: 0x87_FFFFFF,
                disabled: 0x5D_FFFFFF,
                accent,
                on_accent: 0xFF_000000,
                success: 0xFF_6CCB5F,
                caution: 0xFF_FCE100,
                critical: 0xFF_FF99A4,
                divider: 0x15_FFFFFF,
            }
        } else {
            Theme {
                dark,
                bg: if backdrop { 0x00_000000 } else { 0xFF_F3F3F3 },
                card: 0xB3_FFFFFF,
                card_stroke: 0x0F_000000,
                control: 0xB3_FFFFFF,
                control_hover: 0x80_F9F9F9,
                control_stroke: 0x29_000000,
                strong_stroke: 0x72_000000,
                raised: 0xFF_FFFFFF,
                text: 0xE4_000000,
                sub: 0x9E_000000,
                faint: 0x72_000000,
                disabled: 0x5C_000000,
                accent,
                on_accent: 0xFF_FFFFFF,
                success: 0xFF_0F7B0F,
                caution: 0xFF_9D5D00,
                critical: 0xFF_C42B1C,
                divider: 0x0F_000000,
            }
        }
    }
}
