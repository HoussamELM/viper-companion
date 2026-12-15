//! Renders the tray icon: battery percentage digits plus a level bar.

use crate::gfx::*;
use crate::worker::Link;
use windows_sys::Win32::UI::WindowsAndMessaging::HICON;

#[derive(Clone, Copy, PartialEq)]
pub struct IconKey {
    pub size: i32,
    pub pct: Option<u8>,
    pub charging: bool,
    pub link: Link,
    pub light_taskbar: bool,
    pub low: bool,
    /// Battery glyph instead of digits.
    pub battery_style: bool,
}

pub fn render(k: IconKey) -> Canvas {
    let n = k.size as f32;
    let c = Canvas::new_bitmap(k.size, k.size);
    c.clear(0);
    let fg = if k.light_taskbar { 0xFF_1A1A1A } else { 0xFF_FFFFFF };
    let green = if k.light_taskbar { 0xFF_138A0B } else { 0xFF_4BE234 };
    let red = if k.light_taskbar { 0xFF_D42020 } else { 0xFF_FF5A5A };

    match (k.link, k.pct) {
        (Link::Absent, _) | (_, None) => {
            // Mouse outline: "no device".
            let w = n * 0.5;
            let h = n * 0.78;
            let x = (n - w) / 2.0;
            let y = (n - h) / 2.0;
            let sw = (n / 14.0).max(1.2);
            c.stroke_round(x, y, w, h, w / 2.0, sw, with_alpha(fg, 0.7));
            c.line(n / 2.0, y + h * 0.16, n / 2.0, y + h * 0.34, sw, with_alpha(fg, 0.7));
        }
        (link, Some(pct)) => {
            let asleep = link == Link::Asleep;
            if k.battery_style {
                battery_glyph(&c, n, pct, if k.charging { green } else if k.low { red } else { fg }, k.charging, asleep, fg);
                return c;
            }
            let color = if k.charging {
                green
            } else if k.low {
                red
            } else {
                fg
            };
            let color = if asleep { with_alpha(color, 0.6) } else { color };
            let bar_h = (n / 8.0).round().max(2.0);
            let text_h = n - bar_h - (n / 16.0).round().max(1.0);
            let s = pct.to_string();
            // Fit the digits to the icon width.
            let mut size = text_h * 1.08;
            for _ in 0..12 {
                if c.measure(&s, size, Font::Bold) <= n * 1.16 {
                    break;
                }
                size *= 0.92;
            }
            c.text(&s, -n, -n * 0.03, n * 3.0, text_h, size, Font::Bold, color, Align::Center);
            // Level bar.
            let y = n - bar_h;
            c.fill_round(0.0, y, n, bar_h, bar_h / 2.0, with_alpha(color, 0.3));
            let fill = (n * pct as f32 / 100.0).max(bar_h);
            c.fill_round(0.0, y, fill, bar_h, bar_h / 2.0, color);
        }
    }
    c
}

/// Horizontal battery like the Windows battery icon, filled to the level.
fn battery_glyph(c: &Canvas, n: f32, pct: u8, fill: u32, charging: bool, asleep: bool, fg: u32) {
    let a = if asleep { 0.6 } else { 1.0 };
    let sw = (n / 16.0).max(1.0);
    let (bw, bh) = (n * 0.80, n * 0.50);
    let (x, y) = ((n - bw - n * 0.08) / 2.0, (n - bh) / 2.0);
    c.stroke_round(x, y, bw, bh, n * 0.1, sw, with_alpha(fg, a));
    c.fill_round(x + bw + sw * 0.6, y + bh * 0.3, n * 0.07, bh * 0.4, n * 0.03, with_alpha(fg, a));
    let inset = sw * 1.8;
    let iw = (bw - 2.0 * inset) * pct as f32 / 100.0;
    c.fill_round(x + inset, y + inset, iw.max(sw), bh - 2.0 * inset, n * 0.04, with_alpha(fill, a));
    if charging {
        let (cx, cy, k) = (x + bw / 2.0, y + bh / 2.0, n / 32.0);
        let pts = [
            (cx + 2.0 * k, cy - 7.0 * k),
            (cx - 4.5 * k, cy + 1.2 * k),
            (cx - 0.5 * k, cy + 1.2 * k),
            (cx - 2.0 * k, cy + 7.0 * k),
            (cx + 4.5 * k, cy - 1.2 * k),
            (cx + 0.5 * k, cy - 1.2 * k),
        ];
        c.polygon(&pts, if pct >= 50 { 0xFF_000000 } else { fg });
    }
}

pub fn make(k: IconKey) -> HICON {
    render(k).to_hicon()
}

/// The application icon: a green mouse outline with a charge bolt.
pub fn app_icon(size: i32) -> Canvas {
    let n = size as f32;
    let c = Canvas::new_bitmap(size, size);
    c.clear(0);
    let green = 0xFF_44D62C;
    c.fill_round(n * 0.03, n * 0.03, n * 0.94, n * 0.94, n * 0.22, 0xFF_111311);
    c.stroke_round(n * 0.03, n * 0.03, n * 0.94, n * 0.94, n * 0.22, (n / 64.0).max(1.0), 0x30_44D62C);
    let sw = (n * 0.075).max(1.4);
    let (w, h) = (n * 0.44, n * 0.66);
    let (x, y) = ((n - w) / 2.0, (n - h) / 2.0);
    c.stroke_round(x, y, w, h, w / 2.0, sw, green);
    c.line(n / 2.0, y + sw * 0.6, n / 2.0, y + h * 0.3, sw * 0.8, green);
    if size >= 24 {
        let (cx, cy, k) = (n / 2.0, y + h * 0.64, n / 150.0);
        let pts = [
            (cx + 4.0 * k, cy - 16.0 * k),
            (cx - 10.0 * k, cy + 3.0 * k),
            (cx - 1.0 * k, cy + 3.0 * k),
            (cx - 4.0 * k, cy + 16.0 * k),
            (cx + 10.0 * k, cy - 3.0 * k),
            (cx + 1.0 * k, cy - 3.0 * k),
        ];
        c.polygon(&pts, green);
    }
    c
}

/// Writes a multi-size .ico (PNG-compressed entries).
pub fn write_ico(path: &str) {
    let sizes = [16, 20, 24, 32, 40, 48, 64, 256];
    let tmp = std::env::temp_dir();
    let mut images = Vec::new();
    for s in sizes {
        let p = tmp.join(format!("vc-icon-{s}.png"));
        app_icon(s).save_png(p.to_str().unwrap());
        images.push((s, std::fs::read(&p).unwrap_or_default()));
        let _ = std::fs::remove_file(p);
    }
    let mut out = vec![0u8, 0, 1, 0];
    out.extend((images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (s, data) in &images {
        let d = if *s >= 256 { 0 } else { *s as u8 };
        out.extend([d, d, 0, 0, 1, 0, 32, 0]);
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in &images {
        out.extend(data);
    }
    let _ = std::fs::write(path, out);
}
