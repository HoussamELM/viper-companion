//! The flyout panel: layout, painting, hit-testing, keyboard focus and
//! animation state. Pure drawing code; the window plumbing lives in main.rs.
//!
//! Visual language: Windows 11 Fluent tokens (acrylic, Segoe UI Variable,
//! Segoe Fluent Icons, 8 px cards, accent colour) arranged like a macOS
//! Control Center: grouped modules, a battery ring, thick pill sliders,
//! switches and segmented controls, with soft eased animations.

use std::time::Instant;

use crate::gfx::*;
use crate::history::{self, Estimate, Sample};
use crate::theme::Theme;
use crate::worker::{LightState, Link, Saver, State, Target};
use viper_companion::device::{raw_to_pct, Effect, DPI_MAX, DPI_MIN, POLL_RATES};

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
const IC_LINK: char = '\u{E71B}';
const IC_CHEVRON: char = '\u{E76C}';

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
pub const SWATCH_NAMES: [&str; 10] =
    ["Razer green", "Red", "Orange", "Yellow", "Cyan", "Blue", "Purple", "Pink", "White", "Spectrum cycling"];

const RAINBOW: [u32; 7] = [0xFFFF0000, 0xFFFFFF00, 0xFF00FF00, 0xFF00FFFF, 0xFF0000FF, 0xFFFF00FF, 0xFFFF0000];

pub const LOW_OPTIONS: [u8; 4] = [10, 15, 20, 30];
pub const SLEEP_OPTIONS: [u16; 5] = [60, 180, 300, 600, 900];
pub const SAVER_OPTIONS: [Saver; 3] = [Saver::Never, Saver::Low, Saver::Charging];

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

/// Radio groups (segmented controls, tabs, DPI stages).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Seg {
    Tab,
    Stage,
    Poll,
    Range,
    Saver,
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
    Breathe(Target),
    Match,
    Dpi,
    BatteryCard,
    Gear,
    Back,
    Pref(Pref),
    Seg(Seg, usize),
    GitHub,
    Quit,
}

impl Hit {
    /// The focus key: one keyboard stop per radio group.
    pub fn key(self) -> Hit {
        match self {
            Hit::Swatch(t, _) => Hit::Swatch(t, 0),
            Hit::Seg(s, _) => Hit::Seg(s, 0),
            h => h,
        }
    }
    pub fn with_index(self, i: usize) -> Hit {
        match self {
            Hit::Swatch(t, _) => Hit::Swatch(t, i),
            Hit::Seg(s, _) => Hit::Seg(s, i),
            h => h,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
    Battery,
    Settings,
}

/// User preferences shown in the panel.
#[derive(Clone, Copy)]
pub struct Prefs {
    pub autostart: bool,
    pub notifications: bool,
    pub low: u8,
    pub razer_accent: bool,
    pub tray_battery: bool,
    pub saver: Saver,
    pub match_dock: bool,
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
    /// The sub-page shown to the right of Home (kept while sliding back).
    pub sub: Page,
    pub page_tw: Tween,
    pub ring_tw: Tween,
    pub tab: usize,
    pub tab_tw: Tween,
    pub knobs: Vec<(Hit, Tween)>,
    pub synapse: bool,
    pub week: bool,
    pub focus: Option<Hit>,
    /// Draw the focus ring (only after keyboard use, like Windows).
    pub show_focus: bool,
}

impl Ui {
    pub fn new() -> Ui {
        Ui {
            hover: Hit::None,
            drag: Hit::None,
            page: Page::Home,
            sub: Page::Settings,
            page_tw: Tween::idle(0.0),
            ring_tw: Tween::new(0.0, 1.0, 0.75),
            tab: 0,
            tab_tw: Tween::idle(0.0),
            knobs: Vec::new(),
            synapse: false,
            week: false,
            focus: None,
            show_focus: false,
        }
    }

    pub fn animating(&self) -> bool {
        !self.page_tw.done() || !self.ring_tw.done() || !self.tab_tw.done() || self.knobs.iter().any(|(_, t)| !t.done())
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
        let target = if page == Page::Home { 0.0 } else { 1.0 };
        if page != Page::Home {
            self.sub = page;
        }
        self.page_tw = Tween::new(self.page_tw.value(), target, 0.26);
        self.page = page;
        self.hover = Hit::None;
        self.focus = None;
    }

    pub fn set_tab(&mut self, tab: usize) {
        if tab != self.tab {
            self.tab_tw = Tween::new(self.tab_tw.value(), tab as f32, 0.22);
            self.tab = tab;
        }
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
    pub fn inflate(&self, dx: f32, dy: f32) -> Rect {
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
    pub breathe: Rect,
    pub matcher: Rect,
    pub swatches: [Rect; 10],
    pub hue: Rect,
    pub bright: Rect,
    pub present: bool,
    /// Dock following the mouse: header only.
    pub matched: bool,
}

pub enum RowKind {
    Toggle(Pref, Rect),
    Seg(Seg, Vec<Rect>),
}

pub struct Row {
    pub rect: Rect,
    pub label: &'static str,
    pub sub: Option<&'static str>,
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
    pub battery_h: f32,
    pub settings_h: f32,
    // home
    pub battery: Rect,
    pub banner: Option<Rect>,
    pub tabs: Vec<Rect>,
    pub mouse: LightCard,
    pub dock: LightCard,
    pub sens: Rect,
    pub stages: Vec<Rect>,
    pub dpi: Rect,
    pub poll_card: Rect,
    pub polls: Vec<Rect>,
    pub footer_y: f32,
    pub gear: Rect,
    // sub-pages
    pub back: Rect,
    pub chart_card: Rect,
    pub chart: Rect,
    pub ranges: Vec<Rect>,
    pub battery_groups: Vec<Group>,
    pub settings_groups: Vec<Group>,
    pub about_y: f32,
    pub github: Rect,
    pub quit: Rect,
}

fn light_card(target: Target, y: f32, present: bool, matched: bool, s: f32) -> LightCard {
    let x = M * s;
    let w = (WIDTH - 2.0 * M) * s;
    let h = if present && !matched { 160.0 } else { 52.0 } * s;
    let rect = Rect::new(x, y, w, h);
    let power = Rect::new(x + w - 56.0 * s, y + 15.0 * s, 40.0 * s, 22.0 * s);
    let breathe = Rect::new(power.x - 90.0 * s, y + 14.0 * s, 78.0 * s, 24.0 * s);
    let matcher = if matched {
        Rect::new(x + w - 16.0 * s - 72.0 * s, y + 14.0 * s, 72.0 * s, 24.0 * s)
    } else {
        Rect::new(breathe.x - 82.0 * s, y + 14.0 * s, 72.0 * s, 24.0 * s)
    };
    let mut c = LightCard {
        target,
        rect,
        power,
        breathe,
        matcher,
        swatches: [Rect::default(); 10],
        hue: Rect::default(),
        bright: Rect::default(),
        present,
        matched,
    };
    if present && !matched {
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

type RowDef = (&'static str, Option<&'static str>, u8);

fn groups(defs: &[(&'static str, &[RowDef])], mut gy: f32, s: f32) -> (Vec<Group>, f32) {
    let x = M * s;
    let w = (WIDTH - 2.0 * M) * s;
    let right = x + w - 12.0 * s;
    let row_h = 48.0 * s;
    let mut out = Vec::new();
    for (title, rows) in defs {
        let title_y = gy;
        let card = Rect::new(x, gy + 26.0 * s, w, row_h * rows.len() as f32);
        let mut rs = Vec::new();
        for (i, (label, sub, kind)) in rows.iter().enumerate() {
            let r = Rect::new(x, card.y + row_h * i as f32, w, row_h);
            let cy = r.cy();
            let toggle = |p| RowKind::Toggle(p, Rect::new(right - 40.0 * s, cy - 11.0 * s, 40.0 * s, 22.0 * s));
            let kind = match kind {
                0 => toggle(Pref::Autostart),
                1 => toggle(Pref::Notifications),
                2 => RowKind::Seg(Seg::Low, seg_rects(right, cy, &[44.0; 4], s)),
                3 => RowKind::Seg(Seg::Sleep, seg_rects(right, cy, &[38.0; 5], s)),
                4 => RowKind::Seg(Seg::Accent, seg_rects(right, cy, &[72.0, 64.0], s)),
                5 => RowKind::Seg(Seg::Tray, seg_rects(right, cy, &[68.0, 68.0], s)),
                _ => RowKind::Seg(Seg::Saver, seg_rects(right, cy, &[56.0, 72.0, 80.0], s)),
            };
            rs.push(Row { rect: r, label, sub: *sub, kind });
        }
        gy = card.y + card.h + 12.0 * s;
        out.push(Group { title, title_y, card, rows: rs });
    }
    (out, gy)
}

pub fn layout(s: f32, st: &State, matched: bool, banner: bool, tab: usize) -> Layout {
    let x = M * s;
    let w = (WIDTH - 2.0 * M) * s;
    let mouse_present = st.link != Link::Absent;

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
    let half = (w - 4.0 * s) / 2.0;
    let tabs = vec![Rect::new(x + 2.0 * s, y + 2.0 * s, half, 28.0 * s), Rect::new(x + 2.0 * s + half, y + 2.0 * s, half, 28.0 * s)];
    y += 32.0 * s + 8.0 * s;
    let content_y = y;

    let mouse = light_card(Target::Mouse, y, mouse_present, false, s);
    let dock = light_card(Target::Dock, y + mouse.rect.h + 8.0 * s, st.dock_present, matched && st.dock_present, s);
    let light_h = mouse.rect.h + 8.0 * s + dock.rect.h;

    let perf_known = mouse_present && st.perf.is_some();
    let sens = Rect::new(x, y, w, if perf_known { 156.0 } else { 52.0 } * s);
    let n = st.perf.map_or(5, |p| p.stages.count).clamp(1, 5);
    let gap = 6.0 * s;
    let cw = (w - 32.0 * s - gap * (n as f32 - 1.0)) / n as f32;
    let stages = (0..n).map(|i| Rect::new(x + 16.0 * s + (cw + gap) * i as f32, y + 44.0 * s, cw, 48.0 * s)).collect();
    let dpi = Rect::new(x + 16.0 * s, y + 108.0 * s, w - 32.0 * s, 28.0 * s);
    let poll_card = Rect::new(x, y + 164.0 * s, w, 52.0 * s);
    let polls = seg_rects(x + w - 12.0 * s, poll_card.cy(), &[48.0, 48.0, 68.0], s);
    let perf_h = if perf_known { 216.0 * s } else { 52.0 * s };

    let footer_y = content_y + if tab == 0 { light_h } else { perf_h } + 4.0 * s;
    let home_h = footer_y + 44.0 * s;
    let gear = Rect::new(x + w - 36.0 * s, footer_y + 4.0 * s, 36.0 * s, 36.0 * s);

    // ---- sub-pages ----
    let back = Rect::new(x - 2.0 * s, M * s, 36.0 * s, 36.0 * s);
    let top = back.y + back.h + 8.0 * s;

    let chart_card = Rect::new(x, top, w, 208.0 * s);
    let chart = Rect::new(x + 16.0 * s, top + 60.0 * s, w - 56.0 * s, 112.0 * s);
    let ranges = seg_rects(x + w - 12.0 * s, top + 24.0 * s, &[52.0, 62.0], s);
    let (battery_groups, by) = groups(
        &[(
            "Battery",
            &[("Lights off", Some("Saves battery"), 6), ("Low battery alert", None, 2), ("Auto sleep", Some("Saved on the mouse"), 3)],
        )],
        chart_card.y + chart_card.h + 12.0 * s,
        s,
    );
    let battery_h = by;

    let (settings_groups, sy) = groups(
        &[
            ("General", &[("Start with Windows", None, 0), ("Notifications", None, 1)]),
            ("Appearance", &[("Accent colour", None, 4), ("Tray icon", None, 5)]),
        ],
        top,
        s,
    );
    let about_y = sy;
    let settings_h = about_y + 44.0 * s;
    let quit = Rect::new(x + w - 64.0 * s, about_y + 6.0 * s, 64.0 * s, 30.0 * s);
    let github = Rect::new(quit.x - 92.0 * s, about_y + 6.0 * s, 86.0 * s, 30.0 * s);

    Layout {
        s,
        w: (WIDTH * s).round(),
        h: home_h.max(settings_h).max(battery_h).round(),
        home_h: home_h.round(),
        battery_h: battery_h.round(),
        settings_h: settings_h.round(),
        battery,
        banner: banner_r,
        tabs,
        mouse,
        dock,
        sens,
        stages,
        dpi,
        poll_card,
        polls,
        footer_y,
        gear,
        back,
        chart_card,
        chart,
        ranges,
        battery_groups,
        settings_groups,
        about_y,
        github,
        quit,
    }
}

impl Layout {
    pub fn page_h(&self, p: Page) -> f32 {
        match p {
            Page::Home => self.home_h,
            Page::Battery => self.battery_h,
            Page::Settings => self.settings_h,
        }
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
            if l.battery.contains(x, y) {
                return Hit::BatteryCard;
            }
            for (i, r) in l.tabs.iter().enumerate() {
                if r.contains(x, y) {
                    return Hit::Seg(Seg::Tab, i);
                }
            }
            if ui.tab == 0 {
                for c in [&l.mouse, &l.dock] {
                    if !c.present {
                        continue;
                    }
                    let pad = 6.0 * l.s;
                    if c.target == Target::Dock && c.matcher.inflate(0.0, pad).contains(x, y) {
                        return Hit::Match;
                    }
                    if c.matched || !enabled(c.target, st) {
                        continue;
                    }
                    if c.power.inflate(pad, pad).contains(x, y) {
                        return Hit::Power(c.target);
                    }
                    if c.breathe.inflate(0.0, pad).contains(x, y) {
                        return Hit::Breathe(c.target);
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
            } else if st.perf.is_some() && st.link != Link::Absent {
                for (i, r) in l.stages.iter().enumerate() {
                    if r.contains(x, y) {
                        return Hit::Seg(Seg::Stage, i);
                    }
                }
                if l.dpi.inflate(4.0 * l.s, 4.0 * l.s).contains(x, y) {
                    return Hit::Dpi;
                }
                for (i, r) in l.polls.iter().enumerate() {
                    if r.contains(x, y) {
                        return Hit::Seg(Seg::Poll, i);
                    }
                }
            }
        }
        Page::Battery | Page::Settings => {
            if l.back.contains(x, y) {
                return Hit::Back;
            }
            if ui.page == Page::Battery {
                for (i, r) in l.ranges.iter().enumerate() {
                    if r.contains(x, y) {
                        return Hit::Seg(Seg::Range, i);
                    }
                }
            } else {
                if l.github.contains(x, y) {
                    return Hit::GitHub;
                }
                if l.quit.contains(x, y) {
                    return Hit::Quit;
                }
            }
            let gs = if ui.page == Page::Battery { &l.battery_groups } else { &l.settings_groups };
            for g in gs {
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
        Hit::Breathe(_) => Some("Slowly pulse the colour"),
        Hit::Match => Some("Give the dock the same lighting as the mouse"),
        Hit::Seg(Seg::Stage, _) => Some("The DPI button under the mouse switches stages"),
        _ => None,
    }
}

/// Rectangle of a hit target, for tooltips.
pub fn hit_rect(l: &Layout, h: Hit) -> Option<Rect> {
    let c = |t: Target| card(l, t);
    Some(match h {
        Hit::Swatch(t, i) => c(t).swatches[i],
        Hit::Hue(t) => c(t).hue,
        Hit::Power(t) => c(t).power,
        Hit::Breathe(t) => c(t).breathe,
        Hit::Match => l.dock.matcher,
        Hit::Seg(Seg::Stage, i) => *l.stages.get(i)?,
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

/// Pill sliders: the thumb travels between the rounded ends.
pub fn pill_frac(r: &Rect, x: f32) -> f32 {
    ((x - r.x - r.h / 2.0) / (r.w - r.h)).clamp(0.0, 1.0)
}

/// DPI slider is logarithmic so the common 400–3200 range gets most of it.
pub fn dpi_from_frac(f: f32) -> u16 {
    let v = DPI_MIN as f32 * (DPI_MAX as f32 / DPI_MIN as f32).powf(f.clamp(0.0, 1.0));
    ((v / 50.0).round() * 50.0).clamp(DPI_MIN as f32, DPI_MAX as f32) as u16
}

pub fn dpi_to_frac(d: u16) -> f32 {
    ((d.max(DPI_MIN) as f32 / DPI_MIN as f32).ln() / (DPI_MAX as f32 / DPI_MIN as f32).ln()).clamp(0.0, 1.0)
}

pub fn effect_rgb(e: Effect) -> Option<[u8; 3]> {
    match e {
        Effect::Static(c) | Effect::Breathing(c) => Some(c),
        _ => None,
    }
}

pub fn selected_swatch(e: Effect) -> Option<usize> {
    SWATCHES.iter().position(|sw| match (sw, e) {
        (Swatch::Spectrum, Effect::Spectrum) => true,
        (Swatch::Color(a), e) => effect_rgb(e) == Some(*a),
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

fn poll_names() -> Vec<String> {
    POLL_RATES.iter().map(|hz| if *hz == 1000 { "1000 Hz".to_string() } else { hz.to_string() }).collect()
}

// ------------------------------------------------------------------ keyboard stops

pub enum Kind {
    Button,
    Toggle(bool),
    Slider(String),
    Group { selected: Option<usize>, names: Vec<String> },
}

/// One keyboard / screen-reader stop.
pub struct Stop {
    pub hit: Hit,
    pub rect: Rect,
    pub kind: Kind,
    pub name: String,
}

fn group_rect(rs: &[Rect]) -> Rect {
    let (a, b) = (rs[0], rs[rs.len() - 1]);
    Rect::new(a.x, a.y, b.x + b.w - a.x, a.h)
}

/// Every focusable control on the current page, in tab order.
pub fn stops(l: &Layout, v: &View) -> Vec<Stop> {
    let st = v.st;
    let mut out = Vec::new();
    let mut push = |hit: Hit, rect: Rect, kind: Kind, name: String| out.push(Stop { hit, rect, kind, name });
    match v.ui.page {
        Page::Home => {
            push(Hit::BatteryCard, l.battery, Kind::Button, format!("Battery {}", battery_text(v)));
            push(
                Hit::Seg(Seg::Tab, 0),
                group_rect(&l.tabs),
                Kind::Group { selected: Some(v.ui.tab), names: vec!["Lighting".into(), "Performance".into()] },
                "Panel section".into(),
            );
            if v.ui.tab == 0 {
                for c in [&l.mouse, &l.dock] {
                    if !c.present {
                        continue;
                    }
                    let who = if c.target == Target::Mouse { "Mouse" } else { "Dock" };
                    if c.target == Target::Dock {
                        push(Hit::Match, c.matcher, Kind::Toggle(v.prefs.match_dock), "Match dock to mouse".into());
                    }
                    if c.matched {
                        continue;
                    }
                    let lv = light(c.target, st).value;
                    let lit = lv.map_or(false, |x| x.effect != Effect::Off);
                    push(Hit::Power(c.target), c.power, Kind::Toggle(lit), format!("{who} lighting"));
                    let breath = lv.map_or(false, |x| matches!(x.effect, Effect::Breathing(_)));
                    push(Hit::Breathe(c.target), c.breathe, Kind::Toggle(breath), format!("{who} breathing effect"));
                    push(
                        Hit::Swatch(c.target, 0),
                        Rect::new(c.swatches[0].x, c.swatches[0].y, c.swatches[9].x + c.swatches[9].w - c.swatches[0].x, c.swatches[0].h),
                        Kind::Group { selected: lv.and_then(|x| selected_swatch(x.effect)), names: SWATCH_NAMES.iter().map(|s| s.to_string()).collect() },
                        format!("{who} colour"),
                    );
                    let hue = lv.and_then(|x| effect_rgb(x.effect)).map(|c| to_hsv(c).0.round() as i32);
                    push(Hit::Hue(c.target), c.hue, Kind::Slider(hue.map_or("none".into(), |h| format!("hue {h}°"))), format!("{who} custom colour"));
                    let b = lv.map(|x| raw_to_pct(x.brightness));
                    push(Hit::Bright(c.target), c.bright, Kind::Slider(b.map_or("unknown".into(), |b| format!("{b}%"))), format!("{who} brightness"));
                }
            } else if let (Some(p), true) = (st.perf, st.link != Link::Absent) {
                let names = (0..p.stages.count).map(|i| format!("Stage {}, {} DPI", i + 1, p.stages.dpi[i])).collect();
                push(Hit::Seg(Seg::Stage, 0), group_rect(&l.stages), Kind::Group { selected: Some(p.stages.active), names }, "DPI stage".into());
                push(Hit::Dpi, l.dpi, Kind::Slider(format!("{} DPI", p.stages.dpi[p.stages.active])), "Sensitivity".into());
                let sel = POLL_RATES.iter().position(|r| *r == p.poll_hz);
                push(Hit::Seg(Seg::Poll, 0), group_rect(&l.polls), Kind::Group { selected: sel, names: poll_names() }, "Polling rate".into());
            }
            push(Hit::Gear, l.gear, Kind::Button, "Settings".into());
        }
        Page::Battery | Page::Settings => {
            push(Hit::Back, l.back, Kind::Button, "Back".into());
            if v.ui.page == Page::Battery {
                push(
                    Hit::Seg(Seg::Range, 0),
                    group_rect(&l.ranges),
                    Kind::Group { selected: Some(v.ui.week as usize), names: vec!["Last 24 hours".into(), "Last 7 days".into()] },
                    "Battery history".into(),
                );
            }
            let gs = if v.ui.page == Page::Battery { &l.battery_groups } else { &l.settings_groups };
            for g in gs {
                for r in &g.rows {
                    match &r.kind {
                        RowKind::Toggle(p, tr) => {
                            let on = match p {
                                Pref::Autostart => v.prefs.autostart,
                                Pref::Notifications => v.prefs.notifications,
                            };
                            push(Hit::Pref(*p), *tr, Kind::Toggle(on), r.label.into());
                        }
                        RowKind::Seg(id, segs) => {
                            let (names, selected) = seg_state(*id, v);
                            push(Hit::Seg(*id, 0), group_rect(segs), Kind::Group { selected, names }, r.label.into());
                        }
                    }
                }
            }
            if v.ui.page == Page::Settings {
                push(Hit::GitHub, l.github, Kind::Button, "Open the GitHub page".into());
                push(Hit::Quit, l.quit, Kind::Button, "Quit Viper Companion".into());
            }
        }
    }
    out
}

/// Labels and selection of a settings segmented control.
fn seg_state(id: Seg, v: &View) -> (Vec<String>, Option<usize>) {
    match id {
        Seg::Low => (LOW_OPTIONS.iter().map(|p| format!("{p}%")).collect(), LOW_OPTIONS.iter().position(|&p| p == v.prefs.low)),
        Seg::Sleep => (
            SLEEP_OPTIONS.iter().map(|t| format!("{}m", t / 60)).collect(),
            v.st.idle_secs.and_then(|t| SLEEP_OPTIONS.iter().position(|&o| o == t)),
        ),
        Seg::Accent => (vec!["Windows".into(), "Razer".into()], Some(v.prefs.razer_accent as usize)),
        Seg::Tray => (vec!["Number".into(), "Battery".into()], Some(v.prefs.tray_battery as usize)),
        Seg::Saver => (
            vec!["Never".into(), "When low".into(), "On battery".into()],
            SAVER_OPTIONS.iter().position(|o| *o == v.prefs.saver),
        ),
        _ => (Vec::new(), None),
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
    pub history: &'a [Sample],
    pub estimate: Option<Estimate>,
    /// Local time minus UTC, in seconds.
    pub tz: i64,
}

fn battery_text(v: &View) -> String {
    let st = v.st;
    let pct = st.battery.map_or("unknown".to_string(), |p| format!("{p}%"));
    format!("{pct}, {}", status_line(v).0)
}

pub fn paint(c: &Canvas, l: &Layout, v: &View) {
    c.clear(v.th.bg);
    let p = v.ui.page_tw.value();
    if p < 0.999 {
        c.translate(-p * l.w * 0.35, 0.0);
        paint_home(c, l, v);
    }
    if p > 0.001 {
        c.reset_transform();
        c.translate((1.0 - p) * l.w, 0.0);
        if v.ui.sub == Page::Battery {
            paint_battery_page(c, l, v);
        } else {
            paint_settings(c, l, v);
        }
    }
    c.reset_transform();
    if v.ui.show_focus && v.ui.page_tw.done() {
        if let Some(f) = v.ui.focus {
            if let Some(stop) = stops(l, v).into_iter().find(|s| s.hit == f) {
                focus_ring(c, &stop.rect, l.s, v.th);
            }
        }
    }
}

/// Fluent focus visual: 2 px outer ring in the text colour.
fn focus_ring(c: &Canvas, r: &Rect, s: f32, th: &Theme) {
    let o = r.inflate(4.0 * s, 4.0 * s);
    let rad = (o.h / 2.0).min(8.0 * s);
    c.stroke_round(o.x, o.y, o.w, o.h, rad, 2.0 * s, th.text);
    let i = r.inflate(2.0 * s, 2.0 * s);
    c.stroke_round(i.x, i.y, i.w, i.h, (i.h / 2.0).min(6.0 * s), 1.0 * s, if th.dark { 0xB3_000000 } else { 0xB3_FFFFFF });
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
    if k > 0.5 {
        c.fill_circle(kx, r.cy() + 0.8 * s, kr + 0.8 * s, with_alpha(0xFF_000000, 0.18 * k));
    }
    c.fill_circle(kx, r.cy(), kr, dim(mix(th.sub, 0xFF_FFFFFF, k)));
}

/// Small toggle button (Fluent ToggleButton): accent filled when on.
fn chip(c: &Canvas, r: &Rect, s: f32, label: &str, glyph: Option<char>, wave: bool, on: bool, hovered: bool, th: &Theme) {
    let rad = r.h / 2.0;
    if on {
        c.fill_round(r.x, r.y, r.w, r.h, rad, if hovered { mix(th.accent, th.text, 0.1) } else { th.accent });
    } else {
        c.fill_round(r.x, r.y, r.w, r.h, rad, if hovered { th.control_hover } else { th.control });
        c.stroke_round(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0, rad, 1.0, th.control_stroke);
    }
    let fg = if on { th.on_accent } else { th.sub };
    let ix = r.x + 14.0 * s;
    if let Some(g) = glyph {
        c.icon(g, ix, r.cy(), 11.0 * s, fg);
    }
    if wave {
        // A little sine wave for "breathing".
        let mut prev = None;
        for i in 0..=12 {
            let t = i as f32 / 12.0;
            let p = (ix - 6.0 * s + 12.0 * s * t, r.cy() - (t * std::f32::consts::TAU).sin() * 3.0 * s);
            if let Some((px, py)) = prev {
                c.line(px, py, p.0, p.1, 1.4 * s, fg);
            }
            prev = Some(p);
        }
    }
    c.text(label, r.x + 24.0 * s, r.y, r.w - 28.0 * s, r.h, 11.5 * s, Font::Text, fg, Align::Left);
}

/// Thick pill slider (macOS Control Center) with Fluent colours.
fn pill_slider(c: &Canvas, b: &Rect, s: f32, f: Option<f32>, glyph: Option<char>, value: &str, hovered: bool, fade: f32, th: &Theme) {
    let dim = |col: u32| with_alpha(col, fade);
    let rad = b.h / 2.0;
    c.fill_round(b.x, b.y, b.w, b.h, rad, if hovered { th.control_hover } else { th.control });
    c.stroke_round(b.x + 0.5, b.y + 0.5, b.w - 1.0, b.h - 1.0, rad, 1.0, th.control_stroke);
    let Some(f) = f else {
        if let Some(g) = glyph {
            c.icon(g, b.x + rad, b.cy(), 13.0 * s, th.faint);
        }
        return;
    };
    let kx = b.x + rad + (b.w - b.h) * f;
    c.fill_round(b.x, b.y, kx - b.x + rad, b.h, rad, dim(th.accent));
    if let Some(g) = glyph {
        c.icon(g, b.x + rad, b.cy(), 13.0 * s, dim(th.on_accent));
    }
    let over = kx + rad > b.x + b.w - c.measure(value, 12.0 * s, Font::TextSemibold) - 16.0 * s;
    c.text(value, b.x, b.y, b.w - 12.0 * s, b.h, 12.0 * s, Font::TextSemibold, dim(if over { th.on_accent } else { th.sub }), Align::Right);
    let kr = rad - 3.0 * s;
    c.fill_circle(kx, b.cy() + 1.0 * s, kr + 1.0 * s, with_alpha(0xFF_000000, 0.22 * fade));
    c.fill_circle(kx, b.cy(), kr, dim(0xFF_FFFFFF));
}

/// (status line, colour) for the battery card, with the time estimate.
fn status_line(v: &View) -> (String, u32) {
    let (st, th) = (v.st, v.th);
    let pct = if st.link == Link::Absent { None } else { st.battery };
    let low = !st.charging && pct.map_or(false, |p| p <= v.prefs.low);
    let left = match v.estimate {
        Some(Estimate::Left(s)) => Some(format!("{} left", history::human(s))),
        _ => None,
    };
    let full = match v.estimate {
        Some(Estimate::Full(s)) => Some(format!("full in {}", history::human(s))),
        _ => None,
    };
    match st.link {
        Link::Absent => ("Not connected".into(), th.faint),
        Link::Asleep if st.battery_at > 0 && st.battery.is_some() => {
            (format!("Asleep · updated {}", ago(v.now.saturating_sub(st.battery_at))), th.faint)
        }
        Link::Asleep => ("Asleep · move the mouse to wake it".into(), th.faint),
        _ if st.charging && pct.map_or(false, |p| p >= 100) => {
            (if st.link == Link::Wired { "Fully charged · cable" } else { "Fully charged on dock" }.into(), th.success)
        }
        Link::Wired if st.charging => (full.map_or("Charging via cable".into(), |f| format!("Cable · {f}")), th.success),
        Link::Wireless if st.charging => (full.map_or("Charging on dock".into(), |f| format!("On dock · {f}")), th.success),
        _ if low => (left.map_or("Low battery · dock it soon".into(), |l| format!("Low · {l}")), th.critical),
        Link::Wired => ("Connected by cable".into(), th.sub),
        Link::Wireless => (left.map_or("On battery".into(), |l| format!("On battery · {l}")), th.sub),
    }
}

fn paint_home(c: &Canvas, l: &Layout, v: &View) {
    let s = l.s;
    let th = v.th;
    let st = v.st;

    battery_card(c, l, v);

    if let Some(b) = l.banner {
        c.fill_round(b.x, b.y, b.w, b.h, CARD_R * s, with_alpha(th.caution, 0.14));
        c.stroke_round(b.x + 0.5, b.y + 0.5, b.w - 1.0, b.h - 1.0, CARD_R * s, 1.0, with_alpha(th.caution, 0.3));
        c.icon(IC_WARNING, b.x + 20.0 * s, b.cy(), 14.0 * s, th.caution);
        c.text("Razer Synapse is running and may override lighting", b.x + 38.0 * s, b.y, b.w - 46.0 * s, b.h, 12.0 * s, Font::Text, th.text, Align::Left);
    }

    // Lighting / Performance switcher: macOS segmented control, sliding pill.
    let t0 = l.tabs[0];
    let outer = Rect::new(t0.x - 2.0 * s, t0.y - 2.0 * s, t0.w * 2.0 + 4.0 * s, t0.h + 4.0 * s);
    c.fill_round(outer.x, outer.y, outer.w, outer.h, 8.0 * s, if th.dark { 0x24_000000 } else { 0x0D_000000 });
    c.stroke_round(outer.x + 0.5, outer.y + 0.5, outer.w - 1.0, outer.h - 1.0, 8.0 * s, 1.0, th.control_stroke);
    let px = t0.x + t0.w * v.ui.tab_tw.value();
    c.shadow(px, t0.y, t0.w, t0.h, 6.0 * s, 3.0 * s, if th.dark { 0.5 } else { 0.18 });
    c.fill_round(px, t0.y, t0.w, t0.h, 6.0 * s, th.raised);
    for (i, (r, label)) in l.tabs.iter().zip(["Lighting", "Performance"]).enumerate() {
        let sel = v.ui.tab == i;
        if !sel && v.ui.hover == Hit::Seg(Seg::Tab, i) {
            c.fill_round(r.x, r.y, r.w, r.h, 6.0 * s, th.control_hover);
        }
        c.text(label, r.x, r.y, r.w, r.h, 12.5 * s, if sel { Font::TextSemibold } else { Font::Text }, if sel { th.text } else { th.sub }, Align::Center);
    }

    if v.ui.tab == 0 {
        light_card_paint(c, l, &l.mouse, v);
        light_card_paint(c, l, &l.dock, v);
    } else {
        perf_paint(c, l, v);
    }

    // footer
    let fy = l.footer_y;
    let any = enabled(Target::Mouse, st) || enabled(Target::Dock, st);
    let (glyph, msg) = if any { (IC_CHECK, "Changes are saved on the device") } else { (IC_PLUG, "Connect the receiver or dock") };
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
    if v.ui.hover == Hit::BatteryCard {
        c.fill_round(r.x, r.y, r.w, r.h, CARD_R * s, if th.dark { 0x08_FFFFFF } else { 0x40_FFFFFF });
    }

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

    let (cx, cy, rad) = (r.x + 52.0 * s, r.cy(), 31.0 * s);
    let stroke = 6.0 * s;
    c.stroke_circle(cx, cy, rad, stroke, th.control_stroke);
    if let Some(p) = pct {
        c.arc(cx, cy, rad, stroke, 360.0 * p as f32 / 100.0 * v.ui.ring_tw.value(), ring_col);
    }
    let (glyph, gcol) = if st.charging && live { (IC_BOLT, th.success) } else { (IC_MOUSE, if live { th.text } else { th.faint }) };
    c.icon(glyph, cx, cy, 20.0 * s, gcol);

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
    let (line, col) = status_line(v);
    c.text(&line, tx, r.y + 74.0 * s, r.w - 130.0 * s, 20.0 * s, 12.5 * s, Font::Text, col, Align::Left);
    c.icon(IC_CHEVRON, r.x + r.w - 18.0 * s, r.y + 84.0 * s, 11.0 * s, th.faint);

    // connection chip
    let (chip_t, dot) = match st.link {
        Link::Wired => ("Cable", th.success),
        Link::Wireless => ("Wireless", th.success),
        Link::Asleep => ("Asleep", th.caution),
        Link::Absent => ("Offline", th.faint),
    };
    let tw = c.measure(chip_t, 11.5 * s, Font::Text);
    let cw = tw + 26.0 * s;
    let (chx, chy) = (r.x + r.w - cw - 12.0 * s, r.y + 12.0 * s);
    c.fill_round(chx, chy, cw, 22.0 * s, 11.0 * s, th.control);
    c.stroke_round(chx + 0.5, chy + 0.5, cw - 1.0, 22.0 * s - 1.0, 11.0 * s, 1.0, th.control_stroke);
    c.fill_circle(chx + 11.0 * s, chy + 11.0 * s, 3.0 * s, dot);
    c.text(chip_t, chx + 18.0 * s, chy, tw + 6.0 * s, 22.0 * s, 11.5 * s, Font::Text, th.sub, Align::Left);
}

fn light_card_paint(c: &Canvas, l: &Layout, card: &LightCard, v: &View) {
    let s = l.s;
    let th = v.th;
    let st = v.st;
    let r = card.rect;
    card_bg(c, &r, s, th);

    let on = enabled(card.target, st);
    let title = if card.target == Target::Mouse { "Mouse" } else { "Dock" };
    let hx = r.x + 16.0 * s;
    let hy = r.y + 26.0 * s;
    let tcol = if on { th.text } else { th.faint };
    if card.target == Target::Mouse {
        c.icon(IC_MOUSE, hx + 7.0 * s, hy, 14.0 * s, tcol);
    } else {
        // dock glyph: a low pad with the charging contacts
        c.stroke_round(hx, hy + 1.0 * s, 15.0 * s, 6.0 * s, 3.0 * s, 1.3 * s, tcol);
        c.fill_round(hx + 5.5 * s, hy - 3.5 * s, 4.0 * s, 3.0 * s, 1.0 * s, tcol);
    }
    c.text(title, hx + 24.0 * s, r.y, 120.0 * s, 52.0 * s, 14.0 * s, Font::TextSemibold, tcol, Align::Left);

    if !card.present {
        c.text("Not connected", r.x, r.y, r.w - 16.0 * s, r.h, 12.5 * s, Font::Text, th.faint, Align::Right);
        return;
    }
    if card.target == Target::Dock {
        chip(c, &card.matcher, s, "Match", Some(IC_LINK), false, v.prefs.match_dock, v.ui.hover == Hit::Match, th);
    }
    if card.matched {
        let tw = c.measure(title, 14.0 * s, Font::TextSemibold);
        c.text("Same as mouse", hx + 32.0 * s + tw, r.y, 120.0 * s, r.h, 12.5 * s, Font::Text, th.faint, Align::Left);
        return;
    }

    let ls = light(card.target, st);
    let value = ls.value;
    let lit = value.map_or(false, |lv| lv.effect != Effect::Off);
    let k = v.ui.knob(Hit::Power(card.target), lit);
    switch(c, &card.power, s, k, v.ui.hover == Hit::Power(card.target), on, th);
    let breathing = value.map_or(false, |lv| matches!(lv.effect, Effect::Breathing(_)));
    chip(c, &card.breathe, s, "Breathe", None, true, breathing, v.ui.hover == Hit::Breathe(card.target), th);

    // Status under the header when something is waiting or the saver holds it.
    let note = if card.target == Target::Mouse && st.saver_active {
        Some(("Off to save battery", th.faint))
    } else if ls.pending && on {
        Some(("Applies when it wakes", th.caution))
    } else {
        None
    };
    if let Some((t, col)) = note {
        c.text(t, hx, r.y + 34.0 * s, 200.0 * s, 14.0 * s, 10.5 * s, Font::Text, col, Align::Left);
    }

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

    let h = card.hue;
    c.gradient_round(h.x, h.y, h.w, h.h, h.h / 2.0, &RAINBOW, fade);
    if let Some(rgb) = value.and_then(|lv| effect_rgb(lv.effect)) {
        let (hue, sat, _) = to_hsv(rgb);
        if sat > 0.25 && sel.is_none() {
            let kx = h.x + h.w * hue / 360.0;
            c.fill_circle(kx, h.cy() + 1.0 * s, 9.5 * s, with_alpha(0xFF_000000, 0.25 * fade));
            c.fill_circle(kx, h.cy(), 9.0 * s, dim(0xFF_FFFFFF));
            c.fill_circle(kx, h.cy(), 6.0 * s, dim(rgb_u32(rgb)));
        }
    }

    let pct = value.map(|lv| raw_to_pct(lv.brightness));
    let hov = v.ui.hover == Hit::Bright(card.target) || v.ui.drag == Hit::Bright(card.target);
    let label = pct.map_or(String::new(), |p| format!("{p}%"));
    pill_slider(c, &card.bright, s, pct.map(|p| p as f32 / 100.0), Some(IC_SUN), &label, hov, fade, th);
}

fn perf_paint(c: &Canvas, l: &Layout, v: &View) {
    let s = l.s;
    let th = v.th;
    let st = v.st;
    let r = l.sens;
    card_bg(c, &r, s, th);
    let hx = r.x + 16.0 * s;
    // crosshair: sensitivity = aim
    let (cx, cy) = (hx + 7.0 * s, r.y + 26.0 * s);
    c.stroke_circle(cx, cy, 5.5 * s, 1.3 * s, th.text);
    for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        c.line(cx + dx * 3.0 * s, cy + dy * 3.0 * s, cx + dx * 8.0 * s, cy + dy * 8.0 * s, 1.3 * s, th.text);
    }
    c.text("Sensitivity", hx + 24.0 * s, r.y, 160.0 * s, 52.0 * s, 14.0 * s, Font::TextSemibold, th.text, Align::Left);

    let perf = st.perf.filter(|_| st.link != Link::Absent);
    let Some(p) = perf else {
        let msg = match st.link {
            Link::Absent => "Not connected",
            Link::Asleep => "Move the mouse to wake it",
            _ => "Reading from the mouse…",
        };
        c.text(msg, r.x, r.y, r.w - 16.0 * s, r.h, 12.5 * s, Font::Text, th.faint, Align::Right);
        return;
    };
    let note = if st.perf_pending { ("Applies when it wakes", th.caution) } else { ("Saved on the mouse", th.faint) };
    c.text(note.0, r.x, r.y, r.w - 16.0 * s, 52.0 * s, 11.5 * s, Font::Text, note.1, Align::Right);

    for (i, sr) in l.stages.iter().enumerate() {
        let active = p.stages.active == i;
        let hovered = v.ui.hover == Hit::Seg(Seg::Stage, i);
        if active {
            c.fill_round(sr.x, sr.y, sr.w, sr.h, 6.0 * s, th.accent);
        } else {
            c.fill_round(sr.x, sr.y, sr.w, sr.h, 6.0 * s, if hovered { th.control_hover } else { th.control });
            c.stroke_round(sr.x + 0.5, sr.y + 0.5, sr.w - 1.0, sr.h - 1.0, 6.0 * s, 1.0, th.control_stroke);
        }
        let (fg, sub) = if active { (th.on_accent, with_alpha(th.on_accent, 0.75)) } else { (th.text, th.faint) };
        c.text(&p.stages.dpi[i].to_string(), sr.x, sr.y + 6.0 * s, sr.w, 22.0 * s, 15.0 * s, Font::DisplaySemibold, fg, Align::Center);
        c.text("DPI", sr.x, sr.y + 26.0 * s, sr.w, 16.0 * s, 10.5 * s, Font::Text, sub, Align::Center);
    }

    let d = p.stages.dpi[p.stages.active];
    let hov = v.ui.hover == Hit::Dpi || v.ui.drag == Hit::Dpi;
    pill_slider(c, &l.dpi, s, Some(dpi_to_frac(d)), None, &format!("{d} DPI"), hov, 1.0, th);

    let pc = l.poll_card;
    card_bg(c, &pc, s, th);
    c.text("Polling rate", pc.x + 16.0 * s, pc.y, 160.0 * s, pc.h, 13.0 * s, Font::Text, th.text, Align::Left);
    let sel = POLL_RATES.iter().position(|r| *r == p.poll_hz);
    segmented(c, s, &l.polls, &poll_names(), sel, v.ui.hover, Seg::Poll, th);
}

fn header(c: &Canvas, l: &Layout, v: &View, title: &str) {
    let s = l.s;
    let b = l.back;
    if v.ui.hover == Hit::Back {
        c.fill_round(b.x, b.y, b.w, b.h, 6.0 * s, v.th.control_hover);
    }
    c.icon(IC_BACK, b.cx(), b.cy(), 14.0 * s, v.th.text);
    c.text(title, b.x + b.w + 6.0 * s, b.y, 200.0 * s, b.h, 17.0 * s, Font::DisplaySemibold, v.th.text, Align::Left);
}

fn paint_groups(c: &Canvas, l: &Layout, v: &View, gs: &[Group]) {
    let s = l.s;
    let th = v.th;
    for g in gs {
        c.text(g.title, g.card.x + 4.0 * s, g.title_y, 200.0 * s, 26.0 * s, 13.0 * s, Font::TextSemibold, th.text, Align::Left);
        card_bg(c, &g.card, s, th);
        for (i, row) in g.rows.iter().enumerate() {
            let r = row.rect;
            if i > 0 {
                c.fill_rect(r.x + 16.0 * s, r.y, r.w - 32.0 * s, 1.0, th.divider);
            }
            let dim_label = matches!(row.kind, RowKind::Seg(Seg::Sleep, _)) && v.st.link == Link::Absent;
            let label_col = if dim_label { th.faint } else { th.text };
            match row.sub {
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
                    let (labels, selected) = seg_state(*id, v);
                    segmented(c, s, segs, &labels, selected, v.ui.hover, *id, th);
                }
            }
        }
    }
}

fn paint_battery_page(c: &Canvas, l: &Layout, v: &View) {
    let s = l.s;
    let th = v.th;
    header(c, l, v, "Battery");

    let r = l.chart_card;
    card_bg(c, &r, s, th);
    let (title, sub) = match v.estimate {
        Some(Estimate::Left(secs)) => (format!("About {} left", history::human(secs)), "Based on how you've been using it"),
        Some(Estimate::Full(secs)) => (format!("Full in about {}", history::human(secs)), "Charging"),
        Some(Estimate::Charged) => ("Fully charged".to_string(), "Ready to go"),
        None if v.st.charging => ("Charging".to_string(), "Learning how fast it charges"),
        None => ("Estimating…".to_string(), "Needs a bit more use to learn"),
    };
    c.text(&title, r.x + 16.0 * s, r.y + 10.0 * s, 200.0 * s, 22.0 * s, 14.0 * s, Font::TextSemibold, th.text, Align::Left);
    c.text(sub, r.x + 16.0 * s, r.y + 30.0 * s, 190.0 * s, 18.0 * s, 11.0 * s, Font::Text, th.faint, Align::Left);
    let names = vec!["24 h".to_string(), "7 days".to_string()];
    segmented(c, s, &l.ranges, &names, Some(v.ui.week as usize), v.ui.hover, Seg::Range, th);
    chart(c, l, v);

    paint_groups(c, l, v, &l.battery_groups);
}

/// Battery level over the last day or week: accent line on battery, green
/// while charging, soft fill below, gaps where there was no data.
fn chart(c: &Canvas, l: &Layout, v: &View) {
    let s = l.s;
    let th = v.th;
    let a = l.chart;
    let span = if v.ui.week { history::WEEK } else { 86400 } as f64;
    let t1 = v.now as f64;
    let t0 = t1 - span;
    let xof = |t: f64| a.x + ((t - t0) / span) as f32 * a.w;
    let yof = |p: f32| a.y + a.h - a.h * p / 100.0;

    // grid
    for p in [0.0, 50.0, 100.0] {
        let y = yof(p);
        c.fill_rect(a.x, y, a.w, 1.0, th.divider);
        c.text(&format!("{}%", p as u32), a.x + a.w + 4.0 * s, y - 8.0 * s, 36.0 * s, 16.0 * s, 10.0 * s, Font::Text, th.faint, Align::Left);
    }
    // x labels: local clock times (24 h) or weekdays (7 days)
    let local = |t: f64| t + v.tz as f64;
    let ly = a.y + a.h + 4.0 * s;
    if v.ui.week {
        const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        let first_midnight = ((local(t0) / 86400.0).floor() + 1.0) * 86400.0 - v.tz as f64;
        let mut m = first_midnight - 86400.0;
        while m < t1 {
            let (xa, xb) = (xof(m.max(t0)), xof((m + 86400.0).min(t1)));
            if m >= t0 {
                c.fill_rect(xa, a.y, 1.0, a.h, with_alpha(th.divider, 0.6));
            }
            if xb - xa > 26.0 * s {
                let day = ((local(m + 3600.0) / 86400.0).floor() as i64 + 3).rem_euclid(7) as usize;
                c.text(DAYS[day], xa, ly, xb - xa, 16.0 * s, 10.0 * s, Font::Text, th.faint, Align::Center);
            }
            m += 86400.0;
        }
    } else {
        let step = 6.0 * 3600.0;
        let mut t = ((local(t0) / step).ceil() * step) - v.tz as f64;
        while t < t1 - 1800.0 {
            let x = xof(t);
            let hh = ((local(t) / 3600.0).round() as i64).rem_euclid(24);
            c.text(&format!("{hh:02}:00"), x - 20.0 * s, ly, 40.0 * s, 16.0 * s, 10.0 * s, Font::Text, th.faint, Align::Center);
            t += step;
        }
    }

    // data
    let pts: Vec<&Sample> = v.history.iter().filter(|p| p.t as f64 >= t0 - history::GAP as f64).collect();
    if pts.is_empty() {
        c.text("Your battery history will show up here", a.x, a.y, a.w, a.h - 10.0 * s, 12.0 * s, Font::Text, th.faint, Align::Center);
        return;
    }
    let mut seg: Vec<(f32, f32)> = Vec::new();
    let mut seg_charging = false;
    let flush = |seg: &mut Vec<(f32, f32)>, charging: bool| {
        // Battery levels are whole percents, so a slow drain is a staircase.
        // Average points into small x buckets for a smooth line.
        let bucket = 6.0 * s;
        let mut smooth: Vec<(f32, f32, f32)> = Vec::new(); // x sum, y sum, n
        for (i, &(x, y)) in seg.iter().enumerate() {
            let edge = i == 0 || i + 1 == seg.len();
            let n = smooth.len();
            match smooth.last_mut() {
                Some(b) if !edge && n > 1 && x - b.0 / b.2 < bucket => {
                    b.0 += x;
                    b.1 += y;
                    b.2 += 1.0;
                }
                _ => smooth.push((x, y, 1.0)),
            }
        }
        let seg = &mut smooth.iter().map(|b| (b.0 / b.2, b.1 / b.2)).collect::<Vec<_>>();
        if seg.len() >= 2 {
            let col = if charging { th.success } else { th.accent };
            let mut poly = seg.clone();
            poly.push((seg[seg.len() - 1].0, a.y + a.h));
            poly.push((seg[0].0, a.y + a.h));
            c.polygon(&poly, with_alpha(col, 0.16));
            c.polyline(seg, 2.0 * s, col);
        }
    };
    let mut prev: Option<&Sample> = None;
    for p in &pts {
        let pt = (xof((p.t as f64).max(t0)), yof(p.pct as f32));
        match prev {
            Some(q) if p.t - q.t <= history::GAP => {
                if q.charging != p.charging {
                    // Close the old run at this point, start a new colour.
                    seg.push((pt.0, yof(q.pct as f32)));
                    flush(&mut seg, seg_charging);
                seg.clear();
                    seg.push((pt.0, yof(q.pct as f32)));
                }
                seg.push(pt);
            }
            _ => {
                flush(&mut seg, seg_charging);
                seg.clear();
                seg.push(pt);
            }
        }
        seg_charging = p.charging;
        prev = Some(p);
    }
    // Hold the last level up to now if the reading is recent.
    if let Some(q) = prev {
        if v.now.saturating_sub(q.t) <= history::GAP {
            seg.push((xof(t1), yof(q.pct as f32)));
        }
    }
    flush(&mut seg, seg_charging);
}

fn paint_settings(c: &Canvas, l: &Layout, v: &View) {
    let s = l.s;
    let th = v.th;
    header(c, l, v, "Settings");
    paint_groups(c, l, v, &l.settings_groups);

    let ay = l.about_y;
    let fw = v.st.firmware.map_or(String::new(), |(a, b)| format!(" · Firmware {a}.{b}"));
    c.text(&format!("Version {}{fw}", v.version), l.battery.x + 4.0 * s, ay, 180.0 * s, 42.0 * s, 11.5 * s, Font::Text, th.faint, Align::Left);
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
        if let Some(t) = labels.get(i) {
            c.text(t, r.x, r.y, r.w, r.h, 12.0 * s, font, if sel { th.text } else { th.sub }, Align::Center);
        }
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
