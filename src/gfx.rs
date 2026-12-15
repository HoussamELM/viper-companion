//! Thin anti-aliased drawing layer over the GDI+ flat API (ships with Windows,
//! no extra runtime). All coordinates are device pixels.
//!
//! GDI+ is only loaded while something is being drawn: `Session` starts it and
//! shuts it down (unloading its worker thread and caches) when the last session
//! ends, so an idle app holds none of it.

use std::cell::RefCell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Graphics::GdiPlus::*;
use windows_sys::Win32::UI::WindowsAndMessaging::HICON;

thread_local! {
    static GDIP: RefCell<(usize, usize)> = const { RefCell::new((0, 0)) }; // (refcount, token)
    static FAMILIES: RefCell<Vec<(Font, *mut GpFontFamily)>> = const { RefCell::new(Vec::new()) };
}

/// Keeps GDI+ alive while held.
pub struct Session(());

pub fn session() -> Session {
    GDIP.with(|g| {
        let mut g = g.borrow_mut();
        if g.0 == 0 {
            unsafe {
                let input = GdiplusStartupInput {
                    GdiplusVersion: 1,
                    DebugEventCallback: 0,
                    SuppressBackgroundThread: 0,
                    SuppressExternalCodecs: 1,
                };
                GdiplusStartup(&mut g.1, &input, null_mut());
            }
        }
        g.0 += 1;
    });
    Session(())
}

impl Drop for Session {
    fn drop(&mut self) {
        GDIP.with(|g| {
            let mut g = g.borrow_mut();
            g.0 -= 1;
            if g.0 == 0 {
                FAMILIES.with(|f| {
                    for (_, fam) in f.borrow_mut().drain(..) {
                        unsafe { GdipDeleteFontFamily(fam) };
                    }
                });
                unsafe { GdiplusShutdown(g.1) };
            }
        });
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn with_alpha(c: u32, a: f32) -> u32 {
    let base = (c >> 24) as f32;
    (((base * a.clamp(0.0, 1.0)).round() as u32) << 24) | (c & 0x00FF_FFFF)
}

/// Linear blend of two ARGB colours.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |s: u32| {
        let x = ((a >> s) & 0xFF) as f32;
        let y = ((b >> s) & 0xFF) as f32;
        ((x + (y - x) * t).round() as u32) << s
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Font {
    Text,
    TextSemibold,
    Display,
    DisplaySemibold,
    Bold,
    Icons,
}

impl Font {
    fn names(self) -> &'static [&'static str] {
        match self {
            Font::Text => &["Segoe UI Variable Text", "Segoe UI"],
            Font::TextSemibold => &["Segoe UI Variable Text Semibold", "Segoe UI Semibold", "Segoe UI"],
            Font::Display => &["Segoe UI Variable Display", "Segoe UI"],
            Font::DisplaySemibold => &["Segoe UI Variable Display Semibold", "Segoe UI Semibold", "Segoe UI"],
            Font::Bold => &["Segoe UI Variable Display Bold", "Segoe UI"],
            Font::Icons => &["Segoe Fluent Icons", "Segoe MDL2 Assets"],
        }
    }
}

fn family(font: Font) -> *mut GpFontFamily {
    FAMILIES.with(|f| {
        let mut f = f.borrow_mut();
        if let Some((_, fam)) = f.iter().find(|(k, _)| *k == font) {
            return *fam;
        }
        let mut fam = null_mut();
        for n in font.names() {
            let w = wide(n);
            if unsafe { GdipCreateFontFamilyFromName(w.as_ptr(), null_mut(), &mut fam) } == 0 {
                break;
            }
            fam = null_mut();
        }
        f.push((font, fam));
        fam
    })
}

pub struct Canvas {
    g: *mut GpGraphics,
    bitmap: *mut GpBitmap,
    _session: Session,
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteGraphics(self.g);
            if !self.bitmap.is_null() {
                GdipDisposeImage(self.bitmap as *mut GpImage);
            }
        }
    }
}

impl Canvas {
    fn wrap(bmp: *mut GpBitmap, session: Session) -> Canvas {
        unsafe {
            let mut g = null_mut();
            GdipGetImageGraphicsContext(bmp as *mut GpImage, &mut g);
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
            GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
            Canvas { g, bitmap: bmp, _session: session }
        }
    }

    /// Draw into caller-owned premultiplied BGRA pixels (e.g. a DIB section).
    pub fn from_pixels(bits: *mut u8, w: i32, h: i32) -> Canvas {
        let s = session();
        let mut bmp = null_mut();
        // PixelFormat32bppPARGB
        unsafe { GdipCreateBitmapFromScan0(w, h, w * 4, 0x000E200B, bits, &mut bmp) };
        Self::wrap(bmp, s)
    }

    /// Standalone ARGB bitmap (icons, previews).
    pub fn new_bitmap(w: i32, h: i32) -> Canvas {
        let s = session();
        let mut bmp = null_mut();
        // PixelFormat32bppARGB
        unsafe { GdipCreateBitmapFromScan0(w, h, 0, 0x0026200A, null(), &mut bmp) };
        Self::wrap(bmp, s)
    }

    pub fn to_hicon(&self) -> HICON {
        unsafe {
            let mut h: HICON = null_mut();
            GdipFlush(self.g, FlushIntentionSync);
            GdipCreateHICONFromBitmap(self.bitmap, &mut h);
            h
        }
    }

    pub fn save_png(&self, path: &str) {
        unsafe {
            GdipFlush(self.g, FlushIntentionSync);
            let png = windows_sys::core::GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);
            let p = wide(path);
            GdipSaveImageToFile(self.bitmap as *mut GpImage, p.as_ptr(), &png, null());
        }
    }

    pub fn draw_canvas(&self, other: &Canvas, x: f32, y: f32) {
        unsafe {
            GdipFlush(other.g, FlushIntentionSync);
            GdipDrawImage(self.g, other.bitmap as *mut GpImage, x, y);
        }
    }

    pub fn clear(&self, c: u32) {
        unsafe { GdipGraphicsClear(self.g, c) };
    }

    pub fn translate(&self, dx: f32, dy: f32) {
        unsafe {
            GdipResetWorldTransform(self.g);
            GdipTranslateWorldTransform(self.g, dx, dy, MatrixOrderPrepend);
        }
    }

    pub fn reset_transform(&self) {
        unsafe { GdipResetWorldTransform(self.g) };
    }

    fn with_brush(&self, c: u32, f: impl FnOnce(*mut GpBrush)) {
        unsafe {
            let mut b = null_mut();
            GdipCreateSolidFill(c, &mut b);
            f(b as *mut GpBrush);
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }

    fn with_pen(&self, c: u32, w: f32, f: impl FnOnce(*mut GpPen)) {
        unsafe {
            let mut p = null_mut();
            GdipCreatePen1(c, w, UnitPixel, &mut p);
            GdipSetPenLineCap197819(p, LineCapRound, LineCapRound, DashCapRound);
            f(p);
            GdipDeletePen(p);
        }
    }

    fn round_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
        unsafe {
            let mut p = null_mut();
            GdipCreatePath(FillModeAlternate, &mut p);
            let r = r.min(w / 2.0).min(h / 2.0);
            if r <= 0.01 {
                GdipAddPathRectangle(p, x, y, w, h);
            } else {
                let d = r * 2.0;
                GdipAddPathArc(p, x, y, d, d, 180.0, 90.0);
                GdipAddPathArc(p, x + w - d, y, d, d, 270.0, 90.0);
                GdipAddPathArc(p, x + w - d, y + h - d, d, d, 0.0, 90.0);
                GdipAddPathArc(p, x, y + h - d, d, d, 90.0, 90.0);
                GdipClosePathFigure(p);
            }
            p
        }
    }

    pub fn fill_rect(&self, x: f32, y: f32, w: f32, h: f32, c: u32) {
        self.with_brush(c, |b| unsafe {
            GdipFillRectangle(self.g, b, x, y, w, h);
        });
    }

    pub fn fill_round(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: u32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let p = Self::round_path(x, y, w, h, r);
        self.with_brush(c, |b| unsafe {
            GdipFillPath(self.g, b, p);
        });
        unsafe { GdipDeletePath(p) };
    }

    pub fn stroke_round(&self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, c: u32) {
        let p = Self::round_path(x, y, w, h, r);
        self.with_pen(c, width, |pen| unsafe {
            GdipDrawPath(self.g, pen, p);
        });
        unsafe { GdipDeletePath(p) };
    }

    /// Soft drop shadow under a rounded rectangle (macOS-style elevation).
    pub fn shadow(&self, x: f32, y: f32, w: f32, h: f32, r: f32, spread: f32, alpha: f32) {
        let steps = 4;
        for i in (1..=steps).rev() {
            let k = i as f32 / steps as f32;
            let d = spread * k;
            let a = alpha * (1.0 - k * 0.8) / steps as f32;
            self.fill_round(x - d * 0.5, y - d * 0.25, w + d, h + d, r + d * 0.5, with_alpha(0xFF_000000, a));
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, r: f32, c: u32) {
        self.with_brush(c, |b| unsafe {
            GdipFillEllipse(self.g, b, cx - r, cy - r, r * 2.0, r * 2.0);
        });
    }

    pub fn stroke_circle(&self, cx: f32, cy: f32, r: f32, width: f32, c: u32) {
        self.with_pen(c, width, |p| unsafe {
            GdipDrawEllipse(self.g, p, cx - r, cy - r, r * 2.0, r * 2.0);
        });
    }

    /// Clockwise arc starting at 12 o'clock.
    pub fn arc(&self, cx: f32, cy: f32, r: f32, width: f32, sweep: f32, c: u32) {
        if sweep <= 0.1 {
            return;
        }
        self.with_pen(c, width, |p| unsafe {
            GdipDrawArc(self.g, p, cx - r, cy - r, r * 2.0, r * 2.0, -90.0, sweep.min(360.0));
        });
    }

    pub fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, c: u32) {
        self.with_pen(c, width, |p| unsafe {
            GdipDrawLine(self.g, p, x1, y1, x2, y2);
        });
    }

    /// Connected line with round joins (for charts).
    pub fn polyline(&self, pts: &[(f32, f32)], width: f32, c: u32) {
        let v: Vec<PointF> = pts.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        self.with_pen(c, width, |p| unsafe {
            GdipSetPenLineJoin(p, LineJoinRound);
            GdipDrawLines(self.g, p, v.as_ptr(), v.len() as i32);
        });
    }

    pub fn polygon(&self, pts: &[(f32, f32)], c: u32) {
        let v: Vec<PointF> = pts.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        self.with_brush(c, |b| unsafe {
            GdipFillPolygon(self.g, b, v.as_ptr(), v.len() as i32, FillModeAlternate);
        });
    }

    pub fn pie(&self, cx: f32, cy: f32, r: f32, start: f32, sweep: f32, c: u32) {
        self.with_brush(c, |b| unsafe {
            GdipFillPie(self.g, b, cx - r, cy - r, r * 2.0, r * 2.0, start, sweep);
        });
    }

    /// Horizontal multi-stop gradient in a rounded rectangle.
    pub fn gradient_round(&self, x: f32, y: f32, w: f32, h: f32, r: f32, stops: &[u32], alpha: f32) {
        unsafe {
            let p1 = PointF { X: x - 1.0, Y: 0.0 };
            let p2 = PointF { X: x + w + 1.0, Y: 0.0 };
            let mut br = null_mut();
            GdipCreateLineBrush(&p1, &p2, stops[0], stops[stops.len() - 1], WrapModeTileFlipX, &mut br);
            let colors: Vec<u32> = stops.iter().map(|&c| with_alpha(c, alpha)).collect();
            let n = stops.len();
            let pos: Vec<f32> = (0..n).map(|i| i as f32 / (n - 1) as f32).collect();
            GdipSetLinePresetBlend(br, colors.as_ptr(), pos.as_ptr(), n as i32);
            let path = Self::round_path(x, y, w, h, r);
            GdipFillPath(self.g, br as *mut GpBrush, path);
            GdipDeletePath(path);
            GdipDeleteBrush(br as *mut GpBrush);
        }
    }

    /// Vertical two-colour gradient (used for preview wallpapers).
    pub fn vgradient(&self, x: f32, y: f32, w: f32, h: f32, top: u32, bottom: u32) {
        unsafe {
            let p1 = PointF { X: 0.0, Y: y - 1.0 };
            let p2 = PointF { X: 0.0, Y: y + h + 1.0 };
            let mut br = null_mut();
            GdipCreateLineBrush(&p1, &p2, top, bottom, WrapModeTileFlipX, &mut br);
            GdipFillRectangle(self.g, br as *mut GpBrush, x, y, w, h);
            GdipDeleteBrush(br as *mut GpBrush);
        }
    }

    /// Radial glow (used for preview wallpapers).
    pub fn glow(&self, cx: f32, cy: f32, r: f32, c: u32) {
        let steps = 24;
        for i in (1..=steps).rev() {
            let k = i as f32 / steps as f32;
            self.fill_circle(cx, cy, r * k, with_alpha(c, 1.0 / steps as f32 * 1.6));
        }
    }

    fn make_font(&self, size: f32, font: Font) -> *mut GpFont {
        unsafe {
            let fam = family(font);
            let style = if font == Font::Bold { FontStyleBold } else { 0 };
            let mut f = null_mut();
            GdipCreateFont(fam, size, style, UnitPixel, &mut f);
            f
        }
    }

    fn format(align: Align) -> *mut GpStringFormat {
        unsafe {
            let mut f = null_mut();
            // StringFormatFlagsNoWrap | NoClip
            GdipCreateStringFormat(0x1000 | 0x4000, 0, &mut f);
            GdipSetStringFormatAlign(
                f,
                match align {
                    Align::Left => StringAlignmentNear,
                    Align::Center => StringAlignmentCenter,
                    Align::Right => StringAlignmentFar,
                },
            );
            GdipSetStringFormatLineAlign(f, StringAlignmentCenter);
            f
        }
    }

    /// Draw text vertically centred in the box.
    pub fn text(&self, s: &str, x: f32, y: f32, w: f32, h: f32, size: f32, font: Font, c: u32, align: Align) {
        if s.is_empty() || (c >> 24) == 0 {
            return;
        }
        unsafe {
            let f = self.make_font(size, font);
            let fmt = Self::format(align);
            let ws: Vec<u16> = s.encode_utf16().collect();
            let rect = RectF { X: x, Y: y, Width: w, Height: h };
            self.with_brush(c, |b| {
                GdipDrawString(self.g, ws.as_ptr(), ws.len() as i32, f, &rect, fmt, b);
            });
            GdipDeleteStringFormat(fmt);
            GdipDeleteFont(f);
        }
    }

    /// A Segoe Fluent Icons glyph centred at (cx, cy).
    pub fn icon(&self, glyph: char, cx: f32, cy: f32, size: f32, c: u32) {
        let s = glyph.to_string();
        self.text(&s, cx - size, cy - size, size * 2.0, size * 2.0, size, Font::Icons, c, Align::Center);
    }

    pub fn measure(&self, s: &str, size: f32, font: Font) -> f32 {
        unsafe {
            let f = self.make_font(size, font);
            let fmt = Self::format(Align::Left);
            let ws: Vec<u16> = s.encode_utf16().collect();
            let layout = RectF { X: 0.0, Y: 0.0, Width: 10000.0, Height: 1000.0 };
            let mut out = RectF { X: 0.0, Y: 0.0, Width: 0.0, Height: 0.0 };
            GdipMeasureString(self.g, ws.as_ptr(), ws.len() as i32, f, &layout, fmt, &mut out, null_mut(), null_mut());
            GdipDeleteStringFormat(fmt);
            GdipDeleteFont(f);
            out.Width
        }
    }
}

/// HSV (h in 0..360) to RGB.
pub fn hsv(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h = (h.rem_euclid(360.0)) / 60.0;
    let i = h.floor() as i32;
    let f = h - i as f32;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match i {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [(r * 255.0).round() as u8, (g * 255.0).round() as u8, (b * 255.0).round() as u8]
}

/// Returns (hue, saturation, value).
pub fn to_hsv([r, g, b]: [u8; 3]) -> (f32, f32, f32) {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

pub fn rgb_u32([r, g, b]: [u8; 3]) -> u32 {
    0xFF00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32
}
