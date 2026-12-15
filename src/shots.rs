//! `ViperCompanion.exe --screenshots <dir>` renders the README screenshots
//! with the app's own drawing code and sample data, on a generated wallpaper
//! with a taskbar strip. No real desktop is ever captured.

use crate::flyout::{self, Page, Prefs, Tween, Ui};
use crate::gfx::*;
use crate::icon;
use crate::theme::Theme;
use crate::worker::{LightState, Link, State};
use viper_companion::device::{pct_to_raw, Effect, Lighting};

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
    st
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
fn shot(path: &str, dark: bool, page: Page, st: &State) {
    let th = theme_for(dark);
    let prefs = Prefs { autostart: true, notifications: true, low: 20, razer_accent: false, tray_battery: false };
    let l = flyout::layout(S, st.dock_present, st.link != Link::Absent, false);
    let mut ui = Ui::new();
    ui.ring_tw = Tween::idle(1.0);
    if page == Page::Settings {
        ui.page = Page::Settings;
        ui.page_tw = Tween::idle(1.0);
    }

    let (fw, fh) = (l.w, if page == Page::Settings { l.settings_h } else { l.home_h });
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
    let v = flyout::View { st, ui: &ui, th: &th, prefs, now: crate::worker::now_unix(), version: crate::VERSION };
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
    let st = sample_state();
    shot(&format!("{dir}/home-dark.png"), true, Page::Home, &st);
    shot(&format!("{dir}/home-light.png"), false, Page::Home, &st);
    shot(&format!("{dir}/settings-dark.png"), true, Page::Settings, &st);
    shot(&format!("{dir}/settings-light.png"), false, Page::Settings, &st);
    icons_strip(&format!("{dir}/tray-icons.png"));
}
