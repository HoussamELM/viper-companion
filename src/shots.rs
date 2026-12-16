//! `ViperCompanion.exe --screenshots <dir>` renders the README screenshots
//! with the app's own drawing code and sample data, on a generated wallpaper
//! with a taskbar strip. No real desktop is ever captured.

use crate::flyout::{self, Page, Prefs, Tween, Ui};
use crate::gfx::*;
use crate::history::{History, Sample};
use crate::icon;
use crate::theme::Theme;
use crate::worker::{LightState, Link, Perf, Saver, State};
use viper_companion::device::{pct_to_raw, DpiStages, Effect, Lighting};

const S: f32 = 2.0; // render at 200% for crisp images
const MARGIN: f32 = 56.0;
const TASKBAR: f32 = 48.0;

fn sample_state() -> State {
    let mut st = State::new(Some(82), crate::worker::now_unix());
    st.link = Link::Wireless;
    st.charging = true;
    st.firmware = Some((1, 7));
    st.idle_secs = Some(300);
    st.mouse_light = LightState {
        value: Some(Lighting { effect: Effect::Static([0x44, 0xD6, 0x2C]), brightness: pct_to_raw(80) }),
        ..Default::default()
    };
    st.dock_present = true;
    st.dock_light = LightState { value: Some(Lighting { effect: Effect::Spectrum, brightness: pct_to_raw(45) }), ..Default::default() };
    st.perf = Some(Perf { stages: DpiStages { active: 1, count: 5, dpi: [400, 800, 1600, 3200, 6400] }, poll_hz: 1000 });
    st
}

/// A made-up but realistic week: used during the day, PC off at night,
/// docked when it gets low.
fn sample_history(now: u64, tz: i64) -> History {
    let mut h = History::empty();
    let step = 1800;
    let mut t = now - crate::history::WEEK;
    let mut pct = 50.0f32;
    let mut charging = false;
    while t <= now {
        let hour = ((t as i64 + tz).rem_euclid(86400)) / 3600;
        if (1..8).contains(&hour) {
            pct -= 0.05; // asleep overnight
        } else {
            if charging {
                pct = (pct + 15.0).min(100.0);
                if pct >= 100.0 {
                    charging = false;
                }
            } else {
                pct -= 0.7;
                if pct < 18.0 {
                    charging = true;
                }
            }
            h.samples.push(Sample { t, pct: pct.round() as u8, charging });
        }
        t += step;
    }
    h.relearn();
    h
}

fn theme_for(dark: bool) -> Theme {
    let mut th = Theme::new(dark, true, false);
    // Default Windows blue accent, so the docs don't depend on this PC.
    th.accent = if dark { 0xFF_60CDFF } else { 0xFF_005FB8 };
    th
}

fn wallpaper(c: &Canvas, w: f32, h: f32, dark: bool) {
    if dark {
        c.vgradient(0.0, 0.0, w, h, 0xFF_0B1026, 0xFF_1B1240);
        c.glow(w * 0.18, h * 0.30, w * 0.55, 0xFF_2A4BD7);
        c.glow(w * 0.85, h * 0.75, w * 0.60, 0xFF_7B2FD0);
        c.glow(w * 0.55, h * 1.05, w * 0.45, 0xFF_0E9BB5);
    } else {
        c.vgradient(0.0, 0.0, w, h, 0xFF_DCE8FB, 0xFF_F4E9F7);
        c.glow(w * 0.15, h * 0.25, w * 0.55, 0xFF_9CC3FF);
        c.glow(w * 0.90, h * 0.80, w * 0.55, 0xFF_E3B8F5);
        c.glow(w * 0.50, h * 1.05, w * 0.40, 0xFF_A6E8E0);
    }
}

/// One screenshot: wallpaper, taskbar with the tray icon, flyout above it.
fn shot(path: &str, dark: bool, page: Page, tab: usize, week: bool, st: &State, hist: &History, tz: i64) {
    let th = theme_for(dark);
    let prefs = Prefs {
        autostart: true,
        notifications: true,
        low: 20,
        razer_accent: false,
        tray_battery: false,
        saver: Saver::Low,
        match_dock: false,
    };
    let l = flyout::layout(S, st, prefs.match_dock, false, tab);
    let mut ui = Ui::new();
    ui.ring_tw = Tween::idle(1.0);
    ui.tab = tab;
    ui.tab_tw = Tween::idle(tab as f32);
    ui.week = week;
    if page != Page::Home {
        ui.page = page;
        ui.sub = page;
        ui.page_tw = Tween::idle(1.0);
    }

    let (fw, fh) = (l.w, l.page_h(page));
    let w = fw + 2.0 * MARGIN * S;
    let h = fh + MARGIN * S + 12.0 * S + TASKBAR * S;
    let c = Canvas::new_bitmap(w as i32, h as i32);
    wallpaper(&c, w, h, dark);

    // Flyout: shadow, acrylic approximation, 1px border, then the real UI.
    let (fx, fy) = (w - fw - 24.0 * S, MARGIN * S);
    let r = 8.0 * S;
    c.shadow(fx, fy + 8.0 * S, fw, fh, r, 28.0 * S, if dark { 0.55 } else { 0.22 });
    c.fill_round(fx, fy, fw, fh, r, if dark { 0xE6_202020 } else { 0xE0_F3F3F3 });
    c.stroke_round(fx + 0.5, fy + 0.5, fw - 1.0, fh - 1.0, r, S, if dark { 0x40_FFFFFF } else { 0x1A_000000 });
    let ui_canvas = Canvas::new_bitmap(fw as i32, fh as i32);
    let v = flyout::View {
        st,
        ui: &ui,
        th: &th,
        prefs,
        now: crate::worker::now_unix(),
        version: crate::VERSION,
        history: &hist.samples,
        estimate: hist.estimate(hist.samples.last().map_or(0, |s| s.t)),
        tz,
    };
    flyout::paint(&ui_canvas, &l, &v);
    c.draw_canvas(&ui_canvas, fx, fy);

    // Taskbar.
    let ty = h - TASKBAR * S;
    c.fill_rect(0.0, ty, w, TASKBAR * S, if dark { 0xF0_1C1C1C } else { 0xF0_EEEEEE });
    c.fill_rect(0.0, ty, w, 1.0, if dark { 0x20_FFFFFF } else { 0x14_000000 });
    let fg = if dark { 0xFF_FFFFFF } else { 0xFF_1A1A1A };
    let cy = ty + TASKBAR * S / 2.0;
    let clock_w = 74.0 * S;
    let clock_x = w - clock_w - 12.0 * S;
    c.text("14:32", clock_x, cy - 18.0 * S, clock_w, 18.0 * S, 12.0 * S, Font::Text, fg, Align::Right);
    c.text("15/12/2026", clock_x, cy, clock_w, 18.0 * S, 12.0 * S, Font::Text, fg, Align::Right);
    let mut x = clock_x - 18.0 * S;
    for g in ['\u{E767}', '\u{E701}'] {
        c.icon(g, x, cy, 14.0 * S, fg);
        x -= 28.0 * S;
    }
    // Our tray icon, highlighted as if just clicked.
    let ix = x - 6.0 * S;
    c.fill_round(ix - 16.0 * S, cy - 16.0 * S, 32.0 * S, 32.0 * S, 4.0 * S, if dark { 0x15_FFFFFF } else { 0x0F_000000 });
    let key = icon::IconKey {
        size: (16.0 * S) as i32,
        pct: st.battery,
        charging: st.charging,
        link: st.link,
        light_taskbar: !dark,
        low: false,
        battery_style: false,
    };
    let ic = icon::render(key);
    c.draw_canvas(&ic, ix - 8.0 * S, cy - 8.0 * S);
    c.icon('\u{E70E}', ix - 32.0 * S, cy, 12.0 * S, fg);

    c.save_png(path);
}

/// Strip of tray icon states, both styles, on dark and light taskbars.
fn icons_strip(path: &str) {
    let states: [(Option<u8>, bool, Link, bool); 5] = [
        (Some(82), false, Link::Wireless, false),
        (Some(64), true, Link::Wireless, false),
        (Some(12), false, Link::Wireless, true),
        (Some(57), false, Link::Asleep, false),
        (None, false, Link::Absent, false),
    ];
    let cell = 56.0;
    let size = 32;
    let w = cell * states.len() as f32 * 2.0;
    let h = cell * 2.0;
    let c = Canvas::new_bitmap(w as i32, h as i32);
    for (row, light) in [false, true].into_iter().enumerate() {
        c.fill_rect(0.0, row as f32 * cell, w, cell, if light { 0xFF_EEEEEE } else { 0xFF_1C1C1C });
        for style in 0..2 {
            for (i, (pct, charging, link, low)) in states.iter().enumerate() {
                let key = icon::IconKey { size, pct: *pct, charging: *charging, link: *link, light_taskbar: light, low: *low, battery_style: style == 1 };
                let ic = icon::render(key);
                let x = (style * states.len() + i) as f32 * cell + (cell - size as f32) / 2.0;
                c.draw_canvas(&ic, x, row as f32 * cell + (cell - size as f32) / 2.0);
            }
        }
    }
    c.save_png(path);
}

pub fn render_all(dir: &str) {
    let _ = std::fs::create_dir_all(dir);
    let _g = session();
    let tz = 3600; // fixed so the images don't depend on this PC
    let now = crate::worker::now_unix();
    let hist = sample_history(now, tz);
    let mut st = sample_state();
    if let Some(last) = hist.samples.last() {
        st.battery = Some(last.pct);
        st.charging = last.charging;
    }
    for (name, page, tab, week) in [
        ("home", Page::Home, 0, false),
        ("performance", Page::Home, 1, false),
        ("battery", Page::Battery, 0, true),
        ("settings", Page::Settings, 0, false),
    ] {
        shot(&format!("{dir}/{name}-dark.png"), true, page, tab, week, &st, &hist, tz);
        shot(&format!("{dir}/{name}-light.png"), false, page, tab, week, &st, &hist, tz);
    }
    icons_strip(&format!("{dir}/tray-icons.png"));
}
