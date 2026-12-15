//! The flyout panel: layout, painting, hit-testing and animation state.
//! Pure drawing code; the window plumbing lives in main.rs.
//!
//! Visual language: Windows 11 Fluent tokens (acrylic, Segoe UI Variable,
//! Segoe Fluent Icons, 8 px cards, accent colour) arranged like a macOS
//! Control Center: grouped modules, a battery ring, thick pill sliders,
//! switches and segmented controls, with soft eased animations.

use std::time::Instant;

use crate::gfx::*;
use crate::theme::Theme;
use crate::worker::{LightState, Link, State, Target};
use viper_companion::device::{raw_to_pct, Effect};

pub const WIDTH: f32 = 360.0;
const M: f32 = 12.0; // outer margin
const CARD_R: f32 = 8.0;

// Segoe Fluent Icons
const IC_SETTINGS: char = '\u{E713}';
const IC_BACK: char = '\u{E72B}';
const IC_MOUSE: char = '\u{E962}';
const IC_BOLT: char = '\u{E945}';
const IC_SUN: char = '\u{E706}';
const IC_CHECK: char = '\u{E73E}';
const IC_WARNING: char = '\u{E7BA}';
const IC_OPEN: char = '\u{E8A7}';
const IC_PLUG: char = '\u{E83E}';

pub const SWATCHES: [Swatch; 10] = [
    Swatch::Color([0x44, 0xD6, 0x2C]), // Razer green
    Swatch::Color([0xFF, 0x1E, 0x1E]),
    Swatch::Color([0xFF, 0x78, 0x00]),
    Swatch::Color([0xFF, 0xD0, 0x00]),
    Swatch::Color([0x00, 0xE5, 0xFF]),
    Swatch::Color([0x1E, 0x5B, 0xFF]),
    Swatch::Color([0x8A, 0x2B, 0xE2]),
    Swatch::Color([0xFF, 0x3D, 0xB4]),
    Swatch::Color([0xFF, 0xFF, 0xFF]),
    Swatch::Spectrum,
];
const SWATCH_NAMES: [&str; 10] =
    ["Razer green", "Red", "Orange", "Yellow", "Cyan", "Blue", "Purple", "Pink", "White", "Spectrum cycling"];

const RAINBOW: [u32; 7] = [0xFFFF0000, 0xFFFFFF00, 0xFF00FF00, 0xFF00FFFF, 0xFF0000FF, 0xFFFF00FF, 0xFFFF0000];

pub const LOW_OPTIONS: [u8; 4] = [10, 15, 20, 30];
pub const SLEEP_OPTIONS: [u16; 5] = [60, 180, 300, 600, 900];

#[derive(Clone, Copy, PartialEq)]
pub enum Swatch {
    Color([u8; 3]),
    Spectrum,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pref {
    Autostart,
    Notifications,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Seg {
    Low,
    Sleep,
    Accent,
    Tray,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    None,
    Swatch(Target, usize),
    Hue(Target),
    Bright(Target),
    Power(Target),
    Gear,
    Back,
    Pref(Pref),
    Seg(Seg, usize),
    GitHub,
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
    Settings,
}

/// User preferences shown on the settings page.
#[derive(Clone, Copy)]
pub struct Prefs {
    pub autostart: bool,
    pub notifications: bool,
    pub low: u8,
    pub razer_accent: bool,
    pub tray_battery: bool,
}

// ------------------------------------------------------------------ animation

#[derive(Clone, Copy)]
pub struct Tween {
    from: f32,
    to: f32,
    start: Instant,
    dur: f32,
}

impl Tween {
    pub fn new(from: f32, to: f32, dur: f32) -> Tween {
        Tween { from, to, start: Instant::now(), dur }
    }
    pub fn idle(v: f32) -> Tween {
        Tween { from: v, to: v, start: Instant::now(), dur: 0.0 }
    }
    fn t(&self) -> f32 {
        if self.dur <= 0.0 {
            return 1.0;
        }
        (self.start.elapsed().as_secs_f32() / self.dur).min(1.0)
    }
    pub fn value(&self) -> f32 {
        // ease-out cubic: fast start, gentle landing (macOS-like)
        let e = 1.0 - (1.0 - self.t()).powi(3);
        self.from + (self.to - self.from) * e
    }
    pub fn done(&self) -> bool {
        self.t() >= 1.0
    }
}

pub struct Ui {
    pub hover: Hit,
    pub drag: Hit,
    pub page: Page,
    pub page_tw: Tween,
    pub ring_tw: Tween,
    pub knobs: Vec<(Hit, Tween)>,
    pub synapse: bool,
}

impl Ui {
    pub fn new() -> Ui {
        Ui {
            hover: Hit::None,
            drag: Hit::None,
            page: Page::Home,
            page_tw: Tween::idle(0.0),
            ring_tw: Tween::new(0.0, 1.0, 0.75),
            knobs: Vec::new(),
            synapse: false,
        }
    }

    pub fn animating(&self) -> bool {
        !self.page_tw.done() || !self.ring_tw.done() || self.knobs.iter().any(|(_, t)| !t.done())
    }

    /// Start a switch animation towards `on`.
    pub fn flip(&mut self, key: Hit, on: bool) {
        let cur = self.knob(key, !on);
        self.knobs.retain(|(k, _)| *k != key);
        self.knobs.push((key, Tween::new(cur, on as u8 as f32, 0.18)));
    }

    pub fn knob(&self, key: Hit, on: bool) -> f32 {
        match self.knobs.iter().find(|(k, _)| *k == key) {
            Some((_, t)) if !t.done() => t.value(),
            _ => on as u8 as f32,
        }
    }

    pub fn go(&mut self, page: Page) {
        let target = if page == Page::Settings { 1.0 } else { 0.0 };
        self.page_tw = Tween::new(self.page_tw.value(), target, 0.26);
        self.page = page;
        self.hover = Hit::None;
    }
}

// ------------------------------------------------------------------ layout

#[derive(Clone, Copy, Default, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
    fn inflate(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.x - dx, self.y - dy, self.w + 2.0 * dx, self.h + 2.0 * dy)
    }
    fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
}

pub struct LightCard {
    pub target: Target,
    pub rect: Rect,
    pub power: Rect,
    pub swatches: [Rect; 10],
    pub hue: Rect,
    pub bright: Rect,
    pub present: bool,
}

pub enum RowKind {
    Toggle(Pref, Rect),
    Seg(Seg, Vec<Rect>),
}

pub struct Row {
    pub rect: Rect,
    pub label: &'static str,
    pub kind: RowKind,
}

pub struct Group {
    pub title: &'static str,
    pub title_y: f32,
    pub card: Rect,
    pub rows: Vec<Row>,
}

pub struct Layout {
    pub s: f32,
    pub w: f32,
    /// Tallest page; each page has its own height so the window can fit it.
    pub h: f32,
    pub home_h: f32,
    pub settings_h: f32,
    // home
    pub battery: Rect,
    pub banner: Option<Rect>,
    pub mouse: LightCard,
    pub dock: LightCard,
    pub footer_y: f32,
    pub gear: Rect,
    // settings
    pub back: Rect,
    pub groups: Vec<Group>,
    pub about_y: f32,
    pub github: Rect,
    pub quit: Rect,
}

fn light_card(target: Target, y: f32, present: bool, s: f32) -> LightCard {
    let x = M * s;
    let w = (WIDTH - 2.0 * M) * s;
    let h = if present { 160.0 } else { 52.0 } * s;
    let rect = Rect::new(x, y, w, h);
    let mut c = LightCard {
        target,
        rect,
        power: Rect::new(x + w - 56.0 * s, y + 13.0 * s, 40.0 * s, 22.0 * s),
        swatches: [Rect::default(); 10],
        hue: Rect::default(),
        bright: Rect::default(),
        present,
    };
    if present {
        let inner = w - 32.0 * s;
        let cell = inner / 10.0;
        for i in 0..10 {
            c.swatches[i] = Rect::new(x + 16.0 * s + cell * i as f32, y + 46.0 * s, cell, 34.0 * s);
        }
        c.hue = Rect::new(x + 20.0 * s, y + 92.0 * s, w - 40.0 * s, 10.0 * s);
        c.bright = Rect::new(x + 16.0 * s, y + 116.0 * s, inner, 28.0 * s);
    }
    c
}

fn seg_rects(right: f32, cy: f32, widths: &[f32], s: f32) -> Vec<Rect> {
    let total: f32 = widths.iter().sum::<f32>() * s + 4.0 * s;
    let mut x = right - total + 2.0 * s;
    widths
        .iter()
        .map(|w| {
            let r = Rect::new(x, cy - 13.0 * s, w * s, 26.0 * s);
            x += w * s;
            r
        })
        .collect()
}

pub fn layout(s: f32, dock_present: bool, mouse_present: bool, banner: bool) -> Layout {
    let x = M * s;
    let w = (WIDTH - 2.0 * M) * s;

    // ---- home ----
    let battery = Rect::new(x, M * s, w, 104.0 * s);
    let mut y = battery.y + battery.h + 8.0 * s;
    let banner_r = if banner {
        let r = Rect::new(x, y, w, 40.0 * s);
        y += r.h + 8.0 * s;
        Some(r)
    } else {
        None
    };
    let mouse = light_card(Target::Mouse, y, mouse_present, s);
    y += mouse.rect.h + 8.0 * s;
    let dock = light_card(Target::Dock, y, dock_present, s);
    y += dock.rect.h + 4.0 * s;
    let footer_y = y;
    let home_h = footer_y + 44.0 * s;
    let gear = Rect::new(x + w - 36.0 * s, footer_y + 4.0 * s, 36.0 * s, 36.0 * s);

    // ---- settings ----
    let back = Rect::new(x - 2.0 * s, M * s, 36.0 * s, 36.0 * s);
    let mut gy = back.y + back.h + 8.0 * s;
    let right = x + w - 12.0 * s;
    let row_h = 48.0 * s;
    let mut groups = Vec::new();
    let defs: [(&str, [(&str, u8); 2]); 3] = [
        ("General", [("Start with Windows", 0), ("Notifications", 1)]),
        ("Battery", [("Low battery alert", 2), ("Auto sleep", 3)]),
        ("Appearance", [("Accent colour", 4), ("Tray icon", 5)]),
    ];
    for (title, rows) in defs {
        let title_y = gy;
        let card = Rect::new(x, gy + 26.0 * s, w, row_h * rows.len() as f32);
        let mut out = Vec::new();
        for (i, (label, kind)) in rows.iter().enumerate() {
            let r = Rect::new(x, card.y + row_h * i as f32, w, row_h);
            let cy = r.cy();
            let toggle = |p| RowKind::Toggle(p, Rect::new(right - 40.0 * s, cy - 11.0 * s, 40.0 * s, 22.0 * s));
            let kind = match kind {
                0 => toggle(Pref::Autostart),
                1 => toggle(Pref::Notifications),
                2 => RowKind::Seg(Seg::Low, seg_rects(right, cy, &[44.0; 4], s)),
                3 => RowKind::Seg(Seg::Sleep, seg_rects(right, cy, &[38.0; 5], s)),
                4 => RowKind::Seg(Seg::Accent, seg_rects(right, cy, &[72.0, 64.0], s)),
                _ => RowKind::Seg(Seg::Tray, seg_rects(right, cy, &[68.0, 68.0], s)),
            };
            out.push(Row { rect: r, label, kind });
        }
        gy = card.y + card.h + 12.0 * s;
        groups.push(Group { title, title_y, card, rows: out });
    }
    let about_y = gy;
    let settings_h = about_y + 44.0 * s;
    let quit = Rect::new(x + w - 64.0 * s, about_y + 6.0 * s, 64.0 * s, 30.0 * s);
    let github = Rect::new(quit.x - 92.0 * s, about_y + 6.0 * s, 86.0 * s, 30.0 * s);

    Layout {
        s,
        w: (WIDTH * s).round(),
        h: home_h.max(settings_h).round(),
        home_h: home_h.round(),
        settings_h: settings_h.round(),
        battery,
        banner: banner_r,
        mouse,
        dock,
        footer_y,
        gear,
        back,
        groups,
        about_y,
        github,
        quit,
    }
}

// ------------------------------------------------------------------ hit-testing

pub fn hit(l: &Layout, ui: &Ui, x: f32, y: f32, st: &State) -> Hit {
    if !ui.page_tw.done() {
        return Hit::None;
    }
    match ui.page {
        Page::Home => {
            if l.gear.contains(x, y) {
                return Hit::Gear;
            }
            for c in [&l.mouse, &l.dock] {
                if !c.present || !enabled(c.target, st) {
                    continue;
                }
                if c.power.inflate(6.0 * l.s, 6.0 * l.s).contains(x, y) {
                    return Hit::Power(c.target);
                }
                for (i, r) in c.swatches.iter().enumerate() {
                    if r.contains(x, y) {
                        return Hit::Swatch(c.target, i);
                    }
                }
                if c.hue.inflate(0.0, 8.0 * l.s).contains(x, y) {
                    return Hit::Hue(c.target);
                }
                if c.bright.inflate(4.0 * l.s, 4.0 * l.s).contains(x, y) {
                    return Hit::Bright(c.target);
                }
            }
        }
        Page::Settings => {
            if l.back.contains(x, y) {
                return Hit::Back;
            }
            if l.github.contains(x, y) {
                return Hit::GitHub;
            }
            if l.quit.contains(x, y) {
                return Hit::Quit;
            }
            for g in &l.groups {
                for r in &g.rows {
                    match &r.kind {
                        // macOS-style: the whole row flips the switch.
                        RowKind::Toggle(p, _) if r.rect.contains(x, y) => return Hit::Pref(*p),
                        RowKind::Seg(id, segs) => {
                            for (i, sr) in segs.iter().enumerate() {
                                if sr.contains(x, y) {
                                    return Hit::Seg(*id, i);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    Hit::None
}

pub fn tooltip(h: Hit) -> Option<&'static str> {
    match h {
        Hit::Swatch(_, i) => Some(SWATCH_NAMES[i]),
        Hit::Hue(_) => Some("Pick any colour"),
        Hit::Gear => Some("Settings"),
        Hit::Power(_) => Some("Lighting on / off"),
        _ => None,
    }
}

/// Rectangle of a hit target, for tooltips.
pub fn hit_rect(l: &Layout, h: Hit) -> Option<Rect> {
    let card = |t: Target| if t == Target::Mouse { &l.mouse } else { &l.dock };
    Some(match h {
        Hit::Swatch(t, i) => card(t).swatches[i],
        Hit::Hue(t) => card(t).hue,
        Hit::Power(t) => card(t).power,
        Hit::Gear => l.gear,
        _ => return None,
    })
}

pub fn enabled(t: Target, st: &State) -> bool {
    match t {
        Target::Mouse => st.link != Link::Absent,
        Target::Dock => st.dock_present,
    }
}

pub fn light(t: Target, st: &State) -> &LightState {
    match t {
        Target::Mouse => &st.mouse_light,
        Target::Dock => &st.dock_light,
    }
}

pub fn card(l: &Layout, t: Target) -> &LightCard {
    if t == Target::Mouse {
        &l.mouse
    } else {
        &l.dock
    }
}

pub fn frac(r: &Rect, x: f32) -> f32 {
    ((x - r.x) / r.w).clamp(0.0, 1.0)
}

/// Brightness slider: the thumb travels between the pill's rounded ends.
pub fn bright_frac(r: &Rect, x: f32) -> f32 {
    ((x - r.x - r.h / 2.0) / (r.w - r.h)).clamp(0.0, 1.0)
}

fn selected_swatch(e: Effect) -> Option<usize> {
    SWATCHES.iter().position(|sw| match (sw, e) {
        (Swatch::Spectrum, Effect::Spectrum) => true,
        (Swatch::Color(a), Effect::Static(b)) => *a == b,
        _ => false,
    })
}

fn ago(secs: u64) -> String {
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86399 => format!("{} h ago", secs / 3600),
        _ => format!("{} days ago", secs / 86400),
    }
}

// ------------------------------------------------------------------ painting

pub struct View<'a> {
    pub st: &'a State,
    pub ui: &'a Ui,
    pub th: &'a Theme,
    pub prefs: Prefs,
    pub now: u64,
    pub version: &'a str,
}

pub fn paint(c: &Canvas, l: &Layout, v: &View) {
    c.clear(v.th.bg);
    let p = v.ui.page_tw.value();
    if p < 0.999 {
        c.translate(-p * l.w * 0.35, 0.0);
        paint_home(c, l, v, 1.0 - p);
    }
    if p > 0.001 {
        c.translate((1.0 - p) * l.w, 0.0);
        paint_settings(c, l, v);
    }
    c.reset_transform();
}

fn card_bg(c: &Canvas, r: &Rect, s: f32, th: &Theme) {
    c.fill_round(r.x, r.y, r.w, r.h, CARD_R * s, th.card);
    c.stroke_round(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0, CARD_R * s, 1.0, th.card_stroke);
}

/// Windows 11 sized switch with a macOS-style raised white knob.
fn switch(c: &Canvas, r: &Rect, s: f32, k: f32, hovered: bool, enabled: bool, th: &Theme) {
    let dim = |col: u32| if enabled { col } else { with_alpha(col, 0.4) };
    let rad = r.h / 2.0;
    let off_fill = if hovered { th.control_hover } else { th.control };
    c.fill_round(r.x, r.y, r.w, r.h, rad, dim(mix(off_fill, th.accent, k)));
    if k < 1.0 {
        c.stroke_round(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0, rad, 1.0, dim(with_alpha(th.strong_stroke, 1.0 - k)));
    }
    let kr = rad - 3.0 * s;
    let kx = r.x + rad + (r.w - 2.0 * rad) * k;
    let off_knob = th.sub;
    let on_knob = if th.dark { 0xFF_FFFFFF } else { 0xFF_FFFFFF };
    if k > 0.5 {
        c.fill_circle(kx, r.cy() + 0.8 * s, kr + 0.8 * s, with_alpha(0xFF_000000, 0.18 * k));
    }
    c.fill_circle(kx, r.cy(), kr, dim(mix(off_knob, on_knob, k)));
}

fn paint_home(c: &Canvas, l: &Layout, v: &View, alpha: f32) {
    let s = l.s;
    let th = v.th;
    let st = v.st;
    let _ = alpha;

    battery_card(c, l, v);

    if let Some(b) = l.banner {
        c.fill_round(b.x, b.y, b.w, b.h, CARD_R * s, with_alpha(th.caution, 0.14));
        c.stroke_round(b.x + 0.5, b.y + 0.5, b.w - 1.0, b.h - 1.0, CARD_R * s, 1.0, with_alpha(th.caution, 0.3));
        c.icon(IC_WARNING, b.x + 20.0 * s, b.cy(), 14.0 * s, th.caution);
        c.text(
            "Razer Synapse is running and may override lighting",
            b.x + 38.0 * s,
            b.y,
            b.w - 46.0 * s,
            b.h,
            12.0 * s,
            Font::Text,
            th.text,
            Align::Left,
        );
    }

    light_card_paint(c, l, &l.mouse, v);
    light_card_paint(c, l, &l.dock, v);

    // footer
    let fy = l.footer_y;
    let any = enabled(Target::Mouse, st) || enabled(Target::Dock, st);
    let (glyph, msg) = if any {
        (IC_CHECK, "Changes are saved on the device")
    } else {
        (IC_PLUG, "Connect the receiver or dock")
    };
    c.icon(glyph, l.battery.x + 12.0 * s, fy + 22.0 * s, 12.0 * s, th.faint);
    c.text(msg, l.battery.x + 26.0 * s, fy, 240.0 * s, 44.0 * s, 12.0 * s, Font::Text, th.faint, Align::Left);
    let g = l.gear;
    if v.ui.hover == Hit::Gear {
        c.fill_round(g.x, g.y, g.w, g.h, 6.0 * s, th.control_hover);
    }
    c.icon(IC_SETTINGS, g.cx(), g.cy(), 15.0 * s, th.sub);
}

fn battery_card(c: &Canvas, l: &Layout, v: &View) {
    let s = l.s;
    let th = v.th;
    let st = v.st;
    let r = l.battery;
    card_bg(c, &r, s, th);

    let live = matches!(st.link, Link::Wired | Link::Wireless);
    let pct = if st.link == Link::Absent { None } else { st.battery };
    let low = !st.charging && pct.map_or(false, |p| p <= v.prefs.low);
    let ring_col = if st.charging {
        th.success
    } else if low {
        th.critical
    } else if pct.map_or(false, |p| p as f32 <= v.prefs.low as f32 * 1.5) {
        th.caution
    } else {
        th.accent
    };
    let ring_col = if live { ring_col } else { with_alpha(ring_col, 0.45) };

    // ring
    let (cx, cy, rad) = (r.x + 52.0 * s, r.cy(), 31.0 * s);
    let stroke = 6.0 * s;
    c.stroke_circle(cx, cy, rad, stroke, th.control_stroke);
    if let Some(p) = pct {
        c.arc(cx, cy, rad, stroke, 360.0 * p as f32 / 100.0 * v.ui.ring_tw.value(), ring_col);
    }
    let (glyph, gcol) = if st.charging && live { (IC_BOLT, th.success) } else { (IC_MOUSE, if live { th.text } else { th.faint }) };
    c.icon(glyph, cx, cy, 20.0 * s, gcol);

    // text column
    let tx = r.x + 100.0 * s;
    c.text("Viper Ultimate", tx, r.y + 12.0 * s, 160.0 * s, 20.0 * s, 13.0 * s, Font::TextSemibold, th.sub, Align::Left);
    let num_col = if live { th.text } else { th.faint };
    match pct {
        Some(p) => {
            let n = p.to_string();
            let nw = c.measure(&n, 34.0 * s, Font::DisplaySemibold);
            c.text(&n, tx - 2.0 * s, r.y + 30.0 * s, 160.0 * s, 44.0 * s, 34.0 * s, Font::DisplaySemibold, num_col, Align::Left);
            c.text("%", tx + nw - 11.0 * s, r.y + 39.0 * s, 40.0 * s, 32.0 * s, 20.0 * s, Font::Display, with_alpha(num_col, 0.75), Align::Left);
        }
        None => c.text("—", tx, r.y + 30.0 * s, 160.0 * s, 44.0 * s, 34.0 * s, Font::DisplaySemibold, num_col, Align::Left),
    }
    let (line, col) = match st.link {
        Link::Absent => ("Not connected".to_string(), th.faint),
        Link::Asleep if st.battery_at > 0 && st.battery.is_some() => {
            (format!("Asleep · updated {}", ago(v.now.saturating_sub(st.battery_at))), th.faint)
        }
        Link::Asleep => ("Asleep · move the mouse to wake it".to_string(), th.faint),
        Link::Wired if st.charging => ("Charging via cable".to_string(), th.success),
        Link::Wireless if st.charging && pct.map_or(false, |p| p >= 100) => ("Fully charged on dock".to_string(), th.success),
        Link::Wireless if st.charging => ("Charging on dock".to_string(), th.success),
        _ if low => ("Low battery · place it on the dock".to_string(), th.critical),
        Link::Wired => ("Connected by cable".to_string(), th.sub),
        Link::Wireless => ("On battery".to_string(), th.sub),
    };
    c.text(&line, tx, r.y + 74.0 * s, 220.0 * s, 20.0 * s, 12.5 * s, Font::Text, col, Align::Left);

    // connection chip
    let (chip, dot) = match st.link {
        Link::Wired => ("Cable", th.success),
        Link::Wireless => ("Wireless", th.success),
        Link::Asleep => ("Asleep", th.caution),
        Link::Absent => ("Offline", th.faint),
    };
    let tw = c.measure(chip, 11.5 * s, Font::Text);
    let cw = tw + 26.0 * s;
    let (chx, chy) = (r.x + r.w - cw - 12.0 * s, r.y + 12.0 * s);
    c.fill_round(chx, chy, cw, 22.0 * s, 11.0 * s, th.control);
    c.stroke_round(chx + 0.5, chy + 0.5, cw - 1.0, 22.0 * s - 1.0, 11.0 * s, 1.0, th.control_stroke);
    c.fill_circle(chx + 11.0 * s, chy + 11.0 * s, 3.0 * s, dot);
    c.text(chip, chx + 18.0 * s, chy, tw + 6.0 * s, 22.0 * s, 11.5 * s, Font::Text, th.sub, Align::Left);
    if let Some((a, b)) = st.firmware {
        c.text(&format!("Firmware {a}.{b}"), r.x, r.y + r.h - 26.0 * s, r.w - 14.0 * s, 18.0 * s, 11.0 * s, Font::Text, th.disabled, Align::Right);
    }
}

fn light_card_paint(c: &Canvas, l: &Layout, card: &LightCard, v: &View) {
    let s = l.s;
    let th = v.th;
    let st = v.st;
    let r = card.rect;
    card_bg(c, &r, s, th);

    let on = enabled(card.target, st);
    let title = if card.target == Target::Mouse { "Mouse lighting" } else { "Dock lighting" };
    let hx = r.x + 16.0 * s;
    let hy = r.y + 24.0 * s;
    if card.target == Target::Mouse {
        c.icon(IC_MOUSE, hx + 7.0 * s, hy, 14.0 * s, if on { th.text } else { th.faint });
    } else {
        // dock glyph: a low pad with the charging contacts
        let col = if on { th.text } else { th.faint };
        c.stroke_round(hx, hy + 1.0 * s, 15.0 * s, 6.0 * s, 3.0 * s, 1.3 * s, col);
        c.fill_round(hx + 5.5 * s, hy - 3.5 * s, 4.0 * s, 3.0 * s, 1.0 * s, col);
    }
    c.text(title, hx + 24.0 * s, r.y, 200.0 * s, 48.0 * s, 14.0 * s, Font::TextSemibold, if on { th.text } else { th.faint }, Align::Left);

    if !card.present {
        let msg = if card.target == Target::Mouse { "Not connected" } else { "Dock not connected" };
        c.text(msg, r.x, r.y, r.w - 16.0 * s, r.h, 12.5 * s, Font::Text, th.faint, Align::Right);
        return;
    }

    let ls = light(card.target, st);
    let value = ls.value;
    let lit = value.map_or(false, |lv| lv.effect != Effect::Off);
    let k = v.ui.knob(Hit::Power(card.target), lit);
    if ls.pending && on {
        c.text("Applies when the mouse wakes", r.x, r.y, r.w - 66.0 * s, 48.0 * s, 11.5 * s, Font::Text, th.caution, Align::Right);
    }
    switch(c, &card.power, s, k, v.ui.hover == Hit::Power(card.target), on, th);

    // Controls fade when lighting is off, but stay usable: picking a colour
    // turns the light back on.
    let fade = if !on { 0.35 } else { 0.45 + 0.55 * k };
    let dim = |col: u32| with_alpha(col, fade);
    let sel = value.and_then(|lv| selected_swatch(lv.effect));

    for (i, sr) in card.swatches.iter().enumerate() {
        let (cx, cy) = (sr.cx(), sr.cy());
        let hovered = v.ui.hover == Hit::Swatch(card.target, i);
        let rad = if hovered { 11.5 } else { 10.5 } * s;
        match SWATCHES[i] {
            Swatch::Color(rgb) => {
                c.fill_circle(cx, cy, rad, dim(rgb_u32(rgb)));
                c.stroke_circle(cx, cy, rad - 0.5, 1.0, dim(th.control_stroke));
            }
            Swatch::Spectrum => {
                for k in 0..12 {
                    let col = rgb_u32(hsv(k as f32 * 30.0, 0.85, 1.0));
                    c.pie(cx, cy, rad, k as f32 * 30.0 - 90.0, 31.0, dim(col));
                }
            }
        }
        if sel == Some(i) && lit {
            c.stroke_circle(cx, cy, rad + 3.5 * s, 2.0 * s, dim(th.text));
        }
    }

    // hue strip (custom colour)
    let h = card.hue;
    c.gradient_round(h.x, h.y, h.w, h.h, h.h / 2.0, &RAINBOW, fade);
    if let Some(Effect::Static(rgb)) = value.map(|lv| lv.effect) {
        let (hue, sat, _) = to_hsv(rgb);
        if sat > 0.25 && sel.is_none() {
            let kx = h.x + h.w * hue / 360.0;
            c.fill_circle(kx, h.cy() + 1.0 * s, 9.5 * s, with_alpha(0xFF_000000, 0.25 * fade));
            c.fill_circle(kx, h.cy(), 9.0 * s, dim(0xFF_FFFFFF));
            c.fill_circle(kx, h.cy(), 6.0 * s, dim(rgb_u32(rgb)));
        }
    }

    // brightness: thick pill slider (macOS Control Center), Fluent colours
    let b = card.bright;
    let rad = b.h / 2.0;
    let pct = value.map(|lv| raw_to_pct(lv.brightness));
    let f = pct.unwrap_or(0) as f32 / 100.0;
    let hov = v.ui.hover == Hit::Bright(card.target) || v.ui.drag == Hit::Bright(card.target);
    c.fill_round(b.x, b.y, b.w, b.h, rad, if hov { th.control_hover } else { th.control });
    c.stroke_round(b.x + 0.5, b.y + 0.5, b.w - 1.0, b.h - 1.0, rad, 1.0, th.control_stroke);
    let kx = b.x + rad + (b.w - b.h) * f;
    if pct.is_some() {
        c.fill_round(b.x, b.y, kx - b.x + rad, b.h, rad, dim(th.accent));
    }
    c.icon(IC_SUN, b.x + rad, b.cy(), 13.0 * s, if pct.is_some() { dim(th.on_accent) } else { th.faint });
    if let Some(p) = pct {
        c.text(&format!("{p}%"), b.x, b.y, b.w - 12.0 * s, b.h, 12.0 * s, Font::TextSemibold, dim(if f > 0.88 { th.on_accent } else { th.sub }), Align::Right);
        let kr = rad - 3.0 * s;
        c.fill_circle(kx, b.cy() + 1.0 * s, kr + 1.0 * s, with_alpha(0xFF_000000, 0.22 * fade));
        c.fill_circle(kx, b.cy(), kr, dim(0xFF_FFFFFF));
    }
}

fn paint_settings(c: &Canvas, l: &Layout, v: &View) {
    let s = l.s;
    let th = v.th;
    let st = v.st;

    // header
    let b = l.back;
    if v.ui.hover == Hit::Back {
        c.fill_round(b.x, b.y, b.w, b.h, 6.0 * s, th.control_hover);
    }
    c.icon(IC_BACK, b.cx(), b.cy(), 14.0 * s, th.text);
    c.text("Settings", b.x + b.w + 6.0 * s, b.y, 200.0 * s, b.h, 17.0 * s, Font::DisplaySemibold, th.text, Align::Left);

    for g in &l.groups {
        c.text(g.title, g.card.x + 4.0 * s, g.title_y, 200.0 * s, 26.0 * s, 13.0 * s, Font::TextSemibold, th.text, Align::Left);
        card_bg(c, &g.card, s, th);
        for (i, row) in g.rows.iter().enumerate() {
            let r = row.rect;
            if i > 0 {
                c.fill_rect(r.x + 16.0 * s, r.y, r.w - 32.0 * s, 1.0, th.divider);
            }
            let mut label_col = th.text;
            let mut sub: Option<&str> = None;
            if let RowKind::Seg(Seg::Sleep, _) = row.kind {
                if st.link == Link::Absent {
                    label_col = th.faint;
                }
                sub = Some("Saved on the mouse");
            }
            match sub {
                Some(t) => {
                    c.text(row.label, r.x + 16.0 * s, r.y + 6.0 * s, 160.0 * s, 20.0 * s, 13.0 * s, Font::Text, label_col, Align::Left);
                    c.text(t, r.x + 16.0 * s, r.y + 24.0 * s, 160.0 * s, 18.0 * s, 11.0 * s, Font::Text, th.faint, Align::Left);
                }
                None => c.text(row.label, r.x + 16.0 * s, r.y, 180.0 * s, r.h, 13.0 * s, Font::Text, label_col, Align::Left),
            }
            match &row.kind {
                RowKind::Toggle(p, tr) => {
                    let on = match p {
                        Pref::Autostart => v.prefs.autostart,
                        Pref::Notifications => v.prefs.notifications,
                    };
                    let k = v.ui.knob(Hit::Pref(*p), on);
                    switch(c, tr, s, k, v.ui.hover == Hit::Pref(*p), true, th);
                }
                RowKind::Seg(id, segs) => {
                    let labels: Vec<String> = match id {
                        Seg::Low => LOW_OPTIONS.iter().map(|p| format!("{p}%")).collect(),
                        Seg::Sleep => SLEEP_OPTIONS.iter().map(|t| format!("{}m", t / 60)).collect(),
                        Seg::Accent => vec!["Windows".into(), "Razer".into()],
                        Seg::Tray => vec!["Number".into(), "Battery".into()],
                    };
                    let selected = match id {
                        Seg::Low => LOW_OPTIONS.iter().position(|&p| p == v.prefs.low),
                        Seg::Sleep => st.idle_secs.and_then(|t| SLEEP_OPTIONS.iter().position(|&o| o == t)),
                        Seg::Accent => Some(v.prefs.razer_accent as usize),
                        Seg::Tray => Some(v.prefs.tray_battery as usize),
                    };
                    segmented(c, s, segs, &labels, selected, v.ui.hover, *id, th);
                }
            }
        }
    }

    // about / actions
    let ay = l.about_y;
    c.text(
        &format!("Viper Companion {}", v.version),
        l.battery.x + 4.0 * s,
        ay,
        180.0 * s,
        42.0 * s,
        12.0 * s,
        Font::Text,
        th.faint,
        Align::Left,
    );
    button(c, s, &l.github, "GitHub", Some(IC_OPEN), v.ui.hover == Hit::GitHub, th);
    button(c, s, &l.quit, "Quit", None, v.ui.hover == Hit::Quit, th);
}

/// macOS-style segmented control: the selection is a raised pill.
fn segmented(c: &Canvas, s: f32, segs: &[Rect], labels: &[String], selected: Option<usize>, hover: Hit, id: Seg, th: &Theme) {
    let first = segs[0];
    let last = segs[segs.len() - 1];
    let outer = Rect::new(first.x - 2.0 * s, first.y - 2.0 * s, last.x + last.w - first.x + 4.0 * s, first.h + 4.0 * s);
    c.fill_round(outer.x, outer.y, outer.w, outer.h, 7.0 * s, if th.dark { 0x24_000000 } else { 0x0D_000000 });
    c.stroke_round(outer.x + 0.5, outer.y + 0.5, outer.w - 1.0, outer.h - 1.0, 7.0 * s, 1.0, th.control_stroke);
    for (i, r) in segs.iter().enumerate() {
        let sel = selected == Some(i);
        if sel {
            c.shadow(r.x, r.y, r.w, r.h, 5.0 * s, 3.0 * s, if th.dark { 0.5 } else { 0.18 });
            c.fill_round(r.x, r.y, r.w, r.h, 5.0 * s, th.raised);
        } else if hover == Hit::Seg(id, i) {
            c.fill_round(r.x, r.y, r.w, r.h, 5.0 * s, th.control_hover);
        }
        let font = if sel { Font::TextSemibold } else { Font::Text };
        c.text(&labels[i], r.x, r.y, r.w, r.h, 12.0 * s, font, if sel { th.text } else { th.sub }, Align::Center);
    }
}

/// Fluent standard button.
fn button(c: &Canvas, s: f32, r: &Rect, label: &str, icon: Option<char>, hovered: bool, th: &Theme) {
    c.fill_round(r.x, r.y, r.w, r.h, 4.0 * s, if hovered { th.control_hover } else { th.control });
    c.stroke_round(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0, 4.0 * s, 1.0, th.control_stroke);
    match icon {
        Some(g) => {
            c.icon(g, r.x + 16.0 * s, r.cy(), 11.0 * s, th.text);
            c.text(label, r.x + 26.0 * s, r.y, r.w - 30.0 * s, r.h, 12.5 * s, Font::Text, th.text, Align::Center);
        }
        None => c.text(label, r.x, r.y, r.w, r.h, 12.5 * s, Font::Text, th.text, Align::Center),
    }
}
