#![windows_subsystem = "windows"]
//! Viper Companion: a tiny tray app for the Razer Viper Ultimate.

mod a11y;
mod config;
mod flyout;
mod gfx;
mod history;
mod icon;
mod shots;
mod theme;
mod worker;

use std::ptr::{null, null_mut};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::Power::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use config::Config;
use flyout::{Hit, Kind, Layout, Page, Pref, Prefs, Seg, Swatch, Tween, Ui, LOW_OPTIONS, SAVER_OPTIONS, SLEEP_OPTIONS, SWATCHES};
use gfx::{wide, Canvas};
use history::{History, Sample};
use theme::Theme;
use viper_companion::device::{pct_to_raw, raw_to_pct, Effect, Lighting, DPI_MAX, DPI_MIN, POLL_RATES};
use worker::{Cmd, Event, Link, Saver, State, Target};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_URL: &str = env!("CARGO_PKG_REPOSITORY");

const WM_APP_TRAY: u32 = WM_APP + 1;
const WM_APP_STATE: u32 = WM_APP + 2;
const WM_APP_SHOW: u32 = WM_APP + 3;
const WM_MOUSELEAVE: u32 = 0x02A3;
const NIN_SELECT_: u32 = WM_USER;
const NIN_KEYSELECT_: u32 = WM_USER + 1;
const TRAY_ID: u32 = 1;
const TIMER_RESCAN: usize = 1;
const TIMER_FRAME: usize = 2;
const TIMER_TICK: usize = 3;

const ID_OPEN: usize = 1;
const ID_SETTINGS: usize = 2;
const ID_EXIT: usize = 3;
const ID_BATTERY: usize = 4;

const MAIN_CLASS: &str = "ViperCompanionMain";
const FLYOUT_CLASS: &str = "ViperCompanionFlyout";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "Viper Companion";
const DEFAULT_ON: Effect = Effect::Static([0x44, 0xD6, 0x2C]);

struct App {
    main: HWND,
    flyout: HWND,
    shared: Arc<Mutex<State>>,
    tx: Sender<Cmd>,
    cfg: Config,
    icon: HICON,
    icon_key: Option<icon::IconKey>,
    taskbar_created: u32,
    ui: Ui,
    layout: Option<Layout>,
    theme: Theme,
    backdrop: bool,
    prefs: Prefs,
    /// Effect to restore when a lighting switch is turned back on.
    last_on: [Effect; 2],
    hidden_at: Instant,
    shown_at: Instant,
    menu_open: bool,
    open_tw: Tween,
    open_y: (i32, i32),
    frame_timer: bool,
    tip: HWND,
    last_saved_battery: Option<u8>,
    gdip: Option<gfx::Session>,
    history: History,
}

impl a11y::Provider for App {
    fn items(&self) -> Vec<a11y::Item> {
        let Some(l) = &self.layout else { return Vec::new() };
        let st = self.shared.lock().unwrap().clone();
        let v = view(self, &st);
        flyout::stops(l, &v)
            .into_iter()
            .map(|s| {
                let (role, checked, value) = match s.kind {
                    Kind::Button => (a11y::ROLE_BUTTON, None, None),
                    Kind::Toggle(on) => (a11y::ROLE_SWITCH, Some(on), None),
                    Kind::Slider(v) => (a11y::ROLE_SLIDER, None, Some(v)),
                    Kind::Group { selected, names } => {
                        (a11y::ROLE_CHOICE, None, Some(selected.and_then(|i| names.get(i).cloned()).unwrap_or_else(|| "none".into())))
                    }
                };
                a11y::Item { name: s.name, role, checked, value, rect: (s.rect.x, s.rect.y, s.rect.w, s.rect.h) }
            })
            .collect()
    }
    fn focused(&self) -> Option<usize> {
        let f = self.ui.focus?;
        let l = self.layout.as_ref()?;
        let st = self.shared.lock().unwrap().clone();
        flyout::stops(l, &view(self, &st)).iter().position(|s| s.hit == f)
    }
    fn activate(&mut self, i: usize) {
        if let Some(h) = stop_hit(self, i) {
            click(self, h, 0.0);
        }
    }
    fn focus(&mut self, i: usize) {
        if let Some(h) = stop_hit(self, i) {
            self.ui.focus = Some(h);
            redraw(self);
        }
    }
}

fn stop_hit(a: &App, i: usize) -> Option<Hit> {
    let l = a.layout.as_ref()?;
    let st = a.shared.lock().unwrap().clone();
    flyout::stops(l, &view(a, &st)).get(i).map(|s| s.hit)
}

/// Local time minus UTC, in seconds (for the chart's clock labels).
fn tz_offset() -> i64 {
    use windows_sys::Win32::System::Time::*;
    unsafe {
        let mut tz: TIME_ZONE_INFORMATION = std::mem::zeroed();
        let bias = match GetTimeZoneInformation(&mut tz) {
            2 => tz.Bias + tz.DaylightBias, // TIME_ZONE_ID_DAYLIGHT
            _ => tz.Bias + tz.StandardBias,
        };
        -(bias as i64) * 60
    }
}

fn view<'a>(a: &'a App, st: &'a State) -> flyout::View<'a> {
    flyout::View {
        st,
        ui: &a.ui,
        th: &a.theme,
        prefs: a.prefs,
        now: worker::now_unix(),
        version: VERSION,
        history: &a.history.samples,
        estimate: estimate(a, st),
        tz: tz_offset(),
    }
}

/// Time estimate, only while the reading is live (not while asleep).
fn estimate(a: &App, st: &State) -> Option<history::Estimate> {
    if matches!(st.link, Link::Wired | Link::Wireless) && st.battery.is_some() {
        a.history.estimate(worker::now_unix())
    } else {
        None
    }
}

static mut APP: *mut App = null_mut();

fn app() -> &'static mut App {
    unsafe { &mut *APP }
}

fn lo(l: LPARAM) -> i32 {
    (l & 0xFFFF) as u16 as i16 as i32
}
fn hi(l: LPARAM) -> i32 {
    ((l >> 16) & 0xFFFF) as u16 as i16 as i32
}

fn copy_wstr(dst: &mut [u16], s: &str) {
    let mut n = 0;
    for (i, c) in s.encode_utf16().take(dst.len() - 1).enumerate() {
        dst[i] = c;
        n = i + 1;
    }
    dst[n] = 0;
}

fn ti(t: Target) -> usize {
    (t == Target::Dock) as usize
}

// ------------------------------------------------------------------ persistence

fn effect_to_str(e: Effect) -> String {
    match e {
        Effect::Off => "off".into(),
        Effect::Spectrum => "spectrum".into(),
        Effect::Static([r, g, b]) => format!("static:{r:02x}{g:02x}{b:02x}"),
        Effect::Breathing([r, g, b]) => format!("breath:{r:02x}{g:02x}{b:02x}"),
        Effect::Other(n) => format!("other:{n}"),
    }
}

fn effect_from_str(s: &str) -> Option<Effect> {
    let rgb = |h: &str| -> Option<[u8; 3]> {
        let v = u32::from_str_radix(h, 16).ok()?;
        Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
    };
    Some(match s.split_once(':') {
        None if s == "off" => Effect::Off,
        None if s == "spectrum" => Effect::Spectrum,
        Some(("static", h)) => Effect::Static(rgb(h)?),
        Some(("breath", h)) => Effect::Breathing(rgb(h)?),
        Some(("other", n)) => Effect::Other(n.parse().ok()?),
        _ => return None,
    })
}

fn load_light(cfg: &Config, key: &str) -> Option<Lighting> {
    let e = effect_from_str(&cfg.get::<String>(&format!("{key}_effect"), String::new()))?;
    Some(Lighting { effect: e, brightness: cfg.get(&format!("{key}_brightness"), 255u8) })
}

fn save_state(a: &mut App) {
    let st = a.shared.lock().unwrap().clone();
    if let Some(p) = st.battery {
        a.cfg.set("battery", p);
        a.cfg.set("battery_at", st.battery_at);
    }
    for (key, ls) in [("mouse", &st.mouse_light), ("dock", &st.dock_light)] {
        if let Some(l) = ls.value {
            a.cfg.set(&format!("{key}_effect"), effect_to_str(l.effect));
            a.cfg.set(&format!("{key}_brightness"), l.brightness);
        }
    }
    if let Some(t) = st.idle_secs {
        a.cfg.set("idle_secs", t);
    }
    a.cfg.set("mouse_last_on", effect_to_str(a.last_on[0]));
    a.cfg.set("dock_last_on", effect_to_str(a.last_on[1]));
    a.cfg.set("notifications", a.prefs.notifications as u8);
    a.cfg.set("low_threshold", a.prefs.low);
    a.cfg.set("razer_accent", a.prefs.razer_accent as u8);
    a.cfg.set("tray_battery", a.prefs.tray_battery as u8);
    a.cfg.set("saver", SAVER_OPTIONS.iter().position(|o| *o == a.prefs.saver).unwrap_or(0) as u8);
    a.cfg.set("match_dock", a.prefs.match_dock as u8);
    a.cfg.save();
}

// ------------------------------------------------------------------ system helpers

fn trim_memory() {
    unsafe {
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Windows "Efficiency mode" (EcoQoS): the scheduler runs us on efficient
/// cores at low clocks and ignores our timer-resolution requests. Turned off
/// only while the flyout is on screen so animations stay smooth.
fn set_efficiency(on: bool) {
    unsafe {
        let mask = PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION;
        let st = PROCESS_POWER_THROTTLING_STATE { Version: 1, ControlMask: mask, StateMask: if on { mask } else { 0 } };
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            &st as *const _ as *const _,
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        );
    }
}

fn autostart_enabled() -> bool {
    unsafe {
        let k = wide(RUN_KEY);
        let n = wide(RUN_NAME);
        RegGetValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr(), RRF_RT_REG_SZ, null_mut(), null_mut(), null_mut()) == 0
    }
}

fn set_autostart(on: bool) {
    unsafe {
        let k = wide(RUN_KEY);
        let n = wide(RUN_NAME);
        if on {
            let mut buf = [0u16; 1024];
            let len = GetModuleFileNameW(null_mut(), buf.as_mut_ptr(), buf.len() as u32) as usize;
            let exe = String::from_utf16_lossy(&buf[..len]);
            let v = wide(&format!("\"{exe}\""));
            let mut hk: HKEY = null_mut();
            if RegCreateKeyExW(HKEY_CURRENT_USER, k.as_ptr(), 0, null(), 0, KEY_SET_VALUE, null(), &mut hk, null_mut()) == 0 {
                RegSetValueExW(hk, n.as_ptr(), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32);
                RegCloseKey(hk);
            }
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr());
        }
    }
}

/// Is Razer Synapse running? It drives the same device and overrides lighting.
fn synapse_running() -> bool {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&e.szExeFile[..len]).to_ascii_lowercase();
            if name.starts_with("razer synapse") || name.starts_with("razerappengine") {
                found = true;
                break;
            }
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
        found
    }
}

fn open_url(url: &str) {
    unsafe {
        let op = wide("open");
        let u = wide(url);
        ShellExecuteW(null_mut(), op.as_ptr(), u.as_ptr(), null(), null(), SW_SHOWNORMAL);
    }
}

/// Dark context menus (uxtheme ordinal 135 SetPreferredAppMode / 136 FlushMenuThemes).
fn set_menu_theme(dark: bool) {
    unsafe {
        let ux = wide("uxtheme.dll");
        let m = LoadLibraryW(ux.as_ptr());
        if m.is_null() {
            return;
        }
        if let Some(f) = GetProcAddress(m, 135 as *const u8) {
            let f: extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            f(if dark { 2 } else { 3 });
        }
        if let Some(f) = GetProcAddress(m, 136 as *const u8) {
            let f: extern "system" fn() = std::mem::transmute(f);
            f();
        }
    }
}

// ------------------------------------------------------------------ tray

fn tray_data(a: &App) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = a.main;
    nid.uID = TRAY_ID;
    nid
}

fn tooltip_text(st: &State, est: Option<history::Estimate>) -> String {
    use history::{human, Estimate};
    let pct = st.battery.map(|p| format!("{p}%")).unwrap_or_else(|| "—".into());
    let status = match (st.link, est) {
        (Link::Absent, _) => return "Viper Ultimate\nNot connected".into(),
        (Link::Asleep, _) => "Asleep".to_string(),
        (_, Some(Estimate::Full(s))) if st.charging => format!("Charging · full in {}", human(s)),
        (Link::Wired, _) if st.charging => "Charging via cable".into(),
        (Link::Wireless, _) if st.charging => "Charging on dock".into(),
        (Link::Wired, _) => "Wired".into(),
        (Link::Wireless, Some(Estimate::Left(s))) => format!("About {} left", human(s)),
        (Link::Wireless, _) => "On battery".into(),
    };
    format!("Viper Ultimate · {pct}\n{status}")
}

fn tray_add(a: &mut App) {
    let mut nid = tray_data(a);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    nid.uCallbackMessage = WM_APP_TRAY;
    nid.hIcon = a.icon;
    copy_wstr(&mut nid.szTip, "Viper Ultimate");
    unsafe {
        Shell_NotifyIconW(NIM_ADD, &nid);
        nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(NIM_SETVERSION, &nid);
    }
    a.icon_key = None;
    refresh_tray(a);
}

fn refresh_tray(a: &mut App) {
    let st = a.shared.lock().unwrap().clone();
    let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };
    let key = icon::IconKey {
        size,
        pct: st.battery,
        charging: st.charging,
        link: st.link,
        light_taskbar: theme::taskbar_light(),
        low: !st.charging && st.battery.map_or(false, |p| p <= a.prefs.low),
        battery_style: a.prefs.tray_battery,
    };
    let mut nid = tray_data(a);
    nid.uFlags = NIF_TIP | NIF_SHOWTIP;
    if a.icon_key != Some(key) {
        let new = icon::make(key);
        if !new.is_null() {
            if !a.icon.is_null() {
                unsafe { DestroyIcon(a.icon) };
            }
            a.icon = new;
            a.icon_key = Some(key);
            nid.uFlags |= NIF_ICON;
            nid.hIcon = new;
        }
    }
    copy_wstr(&mut nid.szTip, &tooltip_text(&st, estimate(a, &st)));
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
    if a.flyout.is_null() {
        trim_memory();
    }
}

fn notify(a: &App, title: &str, body: &str) {
    if !a.prefs.notifications {
        return;
    }
    let mut nid = tray_data(a);
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = NIIF_NONE | NIIF_RESPECT_QUIET_TIME;
    copy_wstr(&mut nid.szInfoTitle, title);
    copy_wstr(&mut nid.szInfo, body);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
}

fn show_menu(a: &mut App, owner: HWND) {
    unsafe {
        let m = CreatePopupMenu();
        let add = |flags: u32, id: usize, text: &str| {
            let t = wide(text);
            AppendMenuW(m, flags, id, t.as_ptr());
        };
        add(MF_STRING, ID_OPEN, "Open");
        add(MF_STRING, ID_BATTERY, "Battery history");
        add(MF_STRING, ID_SETTINGS, "Settings");
        add(MF_SEPARATOR, 0, "");
        add(MF_STRING, ID_EXIT, "Quit Viper Companion");
        SetMenuDefaultItem(m, ID_OPEN as u32, 0);
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        a.menu_open = true;
        SetForegroundWindow(owner);
        let cmd = TrackPopupMenuEx(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RIGHTALIGN, pt.x, pt.y, owner, null());
        PostMessageW(owner, WM_NULL, 0, 0);
        DestroyMenu(m);
        a.menu_open = false;
        match cmd as usize {
            ID_OPEN => show_flyout(a, Page::Home),
            ID_SETTINGS => show_flyout(a, Page::Settings),
            ID_BATTERY => show_flyout(a, Page::Battery),
            ID_EXIT => {
                DestroyWindow(a.main);
            }
            _ => {}
        }
    }
}

// ------------------------------------------------------------------ flyout window

fn monitor_info(pt: POINT) -> (f32, RECT) {
    unsafe {
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &mut mi);
        let (mut dx, mut dy) = (96u32, 96u32);
        GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        (dx as f32 / 96.0, mi.rcWork)
    }
}

fn icon_anchor(a: &App) -> POINT {
    unsafe {
        let id = NOTIFYICONIDENTIFIER {
            cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: a.main,
            uID: TRAY_ID,
            guidItem: std::mem::zeroed(),
        };
        let mut r: RECT = std::mem::zeroed();
        if Shell_NotifyIconGetRect(&id, &mut r) == 0 && r.right > r.left {
            return POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
        }
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        p
    }
}

fn build_layout(a: &App, scale: f32) -> Layout {
    let st = a.shared.lock().unwrap();
    flyout::layout(scale, &st, a.prefs.match_dock, a.ui.synapse, a.ui.tab)
}

/// Window height: the current page's, or the tallest while sliding between pages.
fn win_h(a: &App, l: &Layout) -> f32 {
    if !a.ui.page_tw.done() {
        l.page_h(Page::Home).max(l.page_h(a.ui.sub))
    } else {
        l.page_h(a.ui.page)
    }
}

/// Window rectangle for a layout, anchored to the tray icon.
fn place(a: &App, l: &Layout) -> (i32, i32, i32, i32, bool) {
    let anchor = icon_anchor(a);
    let (scale, work) = monitor_info(anchor);
    let (w, h) = (l.w as i32, win_h(a, l) as i32);
    let margin = (12.0 * scale) as i32;
    let x = (anchor.x - w / 2).clamp(work.left + margin, work.right - w - margin);
    let top = anchor.y < (work.top + work.bottom) / 2;
    let y = if top { work.top + margin } else { work.bottom - h - margin };
    (x, y, w, h, top)
}

fn show_flyout(a: &mut App, page: Page) {
    if !a.flyout.is_null() {
        if a.ui.page != page {
            go(a, page);
        }
        unsafe { SetForegroundWindow(a.flyout) };
        return;
    }
    set_efficiency(false);
    a.gdip = Some(gfx::session());
    let (scale, _) = monitor_info(icon_anchor(a));
    let dark = theme::apps_dark();
    a.ui = Ui::new();
    a.ui.synapse = synapse_running();
    if page != Page::Home {
        a.ui.page = page;
        a.ui.sub = page;
        a.ui.page_tw = Tween::idle(1.0);
    }
    let l = build_layout(a, scale);
    let (x, y, w, h, top) = place(a, &l);
    let from = if top { y - (18.0 * scale) as i32 } else { y + (18.0 * scale) as i32 };

    unsafe {
        let cls = wide(FLYOUT_CLASS);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            cls.as_ptr(),
            cls.as_ptr(),
            WS_POPUP,
            x,
            from,
            w,
            h,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        a.flyout = hwnd;
        let on: BOOL = dark as BOOL;
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, &on as *const _ as _, 4);
        let corner: i32 = 2; // DWMWCP_ROUND
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, &corner as *const _ as _, 4);
        let backdrop: i32 = 3; // DWMSBT_TRANSIENTWINDOW (acrylic, like Quick Settings)
        a.backdrop = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE as u32, &backdrop as *const _ as _, 4) == 0;
        if a.backdrop {
            let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
            DwmExtendFrameIntoClientArea(hwnd, &m);
        }
        a.theme = Theme::new(dark, a.backdrop, a.prefs.razer_accent);
        a.layout = Some(l);

        let tcls = wide("tooltips_class32");
        a.tip = CreateWindowExW(WS_EX_TOPMOST, tcls.as_ptr(), null(), WS_POPUP | 0x01, 0, 0, 0, 0, hwnd, null_mut(), null_mut(), null());

        a.open_y = (from, y);
        a.open_tw = Tween::new(0.0, 1.0, 0.22);
        a.shown_at = Instant::now();
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
        SetTimer(hwnd, TIMER_TICK, 1000, None);
    }
    start_frames(a);
    let _ = a.tx.send(Cmd::FlyoutOpen(true));
}

fn hide_flyout(a: &mut App) {
    if a.flyout.is_null() {
        return;
    }
    let h = a.flyout;
    a.flyout = null_mut();
    a.layout = None;
    a.tip = null_mut();
    a.frame_timer = false;
    a.hidden_at = Instant::now();
    unsafe { DestroyWindow(h) };
    a.gdip = None; // unloads GDI+ (and its thread) when nothing else draws
    let _ = a.tx.send(Cmd::FlyoutOpen(false));
    save_state(a);
    set_efficiency(true);
    trim_memory();
}

/// Resize/reposition the open flyout to fit its layout and current page.
fn fit_window(a: &mut App) {
    if a.flyout.is_null() || !a.open_tw.done() {
        return;
    }
    let Some(l) = &a.layout else { return };
    let (x, y, w, h, _) = place(a, l);
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(a.flyout, &mut r);
        if r.left != x || r.top != y || r.right - r.left != w || r.bottom - r.top != h {
            a.open_y = (y, y);
            SetWindowPos(a.flyout, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// Re-layout when devices appear/disappear while the flyout is open.
fn relayout(a: &mut App) {
    let Some(old) = &a.layout else { return };
    let l = build_layout(a, old.s);
    let changed = l.h != old.h
        || l.home_h != old.home_h
        || l.mouse.present != old.mouse.present
        || l.dock.present != old.dock.present
        || l.dock.matched != old.dock.matched
        || l.stages.len() != old.stages.len()
        || l.sens.h != old.sens.h;
    if changed {
        a.layout = Some(l);
        fit_window(a);
    }
}

fn go(a: &mut App, page: Page) {
    a.ui.go(page);
    fit_window(a);
    start_frames(a);
}

fn start_frames(a: &mut App) {
    if !a.flyout.is_null() && !a.frame_timer {
        a.frame_timer = true;
        unsafe { SetTimer(a.flyout, TIMER_FRAME, 15, None) };
    }
    redraw(a);
}

fn paint_flyout(a: &mut App, hwnd: HWND) {
    unsafe {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        if let Some(l) = &a.layout {
            let mut cr: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut cr);
            let (w, h) = (l.w as i32, cr.bottom.max(1));
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            let mut bits: *mut core::ffi::c_void = null_mut();
            let mem = CreateCompatibleDC(hdc);
            let bmp = CreateDIBSection(hdc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let old = SelectObject(mem, bmp);
            {
                let c = Canvas::from_pixels(bits as *mut u8, w, h);
                let st = a.shared.lock().unwrap().clone();
                flyout::paint(&c, l, &view(a, &st));
            }
            BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old);
            DeleteObject(bmp);
            DeleteDC(mem);
        }
        EndPaint(hwnd, &ps);
    }
}

fn redraw(a: &App) {
    if !a.flyout.is_null() {
        unsafe { InvalidateRect(a.flyout, null(), 0) };
    }
}

// ------------------------------------------------------------------ actions

fn current_light(a: &App, t: Target) -> Option<Lighting> {
    flyout::light(t, &a.shared.lock().unwrap()).value
}

/// A colour in the card's current mode: breathing stays breathing.
fn in_mode(a: &App, t: Target, rgb: [u8; 3]) -> Effect {
    match current_light(a, t).map(|l| l.effect) {
        Some(Effect::Breathing(_)) => Effect::Breathing(rgb),
        _ => Effect::Static(rgb),
    }
}

/// Optimistically update one device's lighting and queue the writes.
/// Returns whether the light went on/off.
fn set_light_one(a: &mut App, t: Target, effect: Option<Effect>, brightness: Option<u8>) -> Option<bool> {
    let was_lit = current_light(a, t).map_or(false, |l| l.effect != Effect::Off);
    let mut st = a.shared.lock().unwrap();
    if !flyout::enabled(t, &st) {
        return None;
    }
    let ls = match t {
        Target::Mouse => &mut st.mouse_light,
        Target::Dock => &mut st.dock_light,
    };
    let cur = ls.value.unwrap_or(Lighting { effect: Effect::Off, brightness: 255 });
    let mut next = cur;
    let mut bump = None;
    if let Some(e) = effect {
        next.effect = e;
        // Picking a colour while the LED is at 0% would look like nothing happened.
        if e != Effect::Off && cur.brightness == 0 && brightness.is_none() {
            next.brightness = 255;
            bump = Some(255);
        }
    }
    if let Some(b) = brightness {
        next.brightness = b;
    }
    if Some(next) == ls.value && bump.is_none() {
        return None;
    }
    ls.value = Some(next);
    ls.busy = true;
    if let Some(e) = effect.filter(|e| Some(*e) != Some(cur.effect) || ls.value.is_none()) {
        let _ = a.tx.send(Cmd::Effect(t, e));
    }
    if let Some(b) = brightness.or(bump).filter(|b| *b != cur.brightness) {
        let _ = a.tx.send(Cmd::Brightness(t, b));
    }
    drop(st);
    let lit = next.effect != Effect::Off;
    (lit != was_lit).then_some(lit)
}

fn set_light(a: &mut App, t: Target, effect: Option<Effect>, brightness: Option<u8>) {
    let mut targets = vec![t];
    if t == Target::Mouse && a.prefs.match_dock {
        targets.push(Target::Dock);
    }
    for t in targets {
        if let Some(lit) = set_light_one(a, t, effect, brightness) {
            a.ui.flip(Hit::Power(t), lit);
            start_frames(a);
        }
        if let Some(e) = effect.filter(|e| *e != Effect::Off) {
            a.last_on[ti(t)] = e;
        }
    }
    redraw(a);
}

/// Copy the mouse's lighting to the dock (Match turned on).
fn mirror_to_dock(a: &mut App) {
    if let Some(m) = current_light(a, Target::Mouse) {
        if set_light_one(a, Target::Dock, Some(m.effect), Some(m.brightness)).is_some() {
            a.ui.flip(Hit::Power(Target::Dock), m.effect != Effect::Off);
        }
    }
}

fn perf(a: &App) -> Option<worker::Perf> {
    a.shared.lock().unwrap().perf
}

fn set_dpi(a: &mut App, dpi: u16) {
    let Some(mut p) = perf(a) else { return };
    let i = p.stages.active.min(4);
    let dpi = dpi.clamp(DPI_MIN, DPI_MAX);
    if p.stages.dpi[i] == dpi {
        return;
    }
    p.stages.dpi[i] = dpi;
    let _ = a.tx.send(Cmd::Dpi(p.stages));
    a.shared.lock().unwrap().perf = Some(p);
    redraw(a);
}

fn apply_drag(a: &mut App, hit: Hit, x: f32) {
    let Some(l) = &a.layout else { return };
    match hit {
        Hit::Hue(t) => {
            let f = flyout::frac(&flyout::card(l, t).hue, x);
            let e = in_mode(a, t, gfx::hsv(f * 360.0, 1.0, 1.0));
            set_light(a, t, Some(e), None);
        }
        Hit::Bright(t) => {
            let f = flyout::pill_frac(&flyout::card(l, t).bright, x);
            set_light(a, t, None, Some(pct_to_raw((f * 100.0).round() as u8)));
        }
        Hit::Dpi => {
            let f = flyout::pill_frac(&l.dpi, x);
            set_dpi(a, flyout::dpi_from_frac(f));
        }
        _ => {}
    }
}

fn click(a: &mut App, h: Hit, x: f32) {
    match h {
        Hit::Swatch(t, i) => {
            let e = match SWATCHES[i] {
                Swatch::Spectrum => Effect::Spectrum,
                Swatch::Color(rgb) => in_mode(a, t, rgb),
            };
            set_light(a, t, Some(e), None);
        }
        Hit::Power(t) => {
            let cur = current_light(a, t).map(|l| l.effect).unwrap_or(Effect::Off);
            if cur == Effect::Off {
                let e = match a.last_on[ti(t)] {
                    Effect::Off | Effect::Other(_) => DEFAULT_ON,
                    e => e,
                };
                set_light(a, t, Some(e), None);
            } else {
                a.last_on[ti(t)] = cur;
                set_light(a, t, Some(Effect::Off), None);
            }
        }
        Hit::Breathe(t) => {
            let cur = current_light(a, t).map(|l| l.effect).unwrap_or(Effect::Off);
            let e = match cur {
                Effect::Breathing(c) => Effect::Static(c),
                Effect::Static(c) => Effect::Breathing(c),
                // Spectrum / off: breathe the last colour used.
                _ => match a.last_on[ti(t)] {
                    Effect::Static(c) | Effect::Breathing(c) => Effect::Breathing(c),
                    _ => Effect::Breathing([0x44, 0xD6, 0x2C]),
                },
            };
            set_light(a, t, Some(e), None);
        }
        Hit::Match => {
            a.prefs.match_dock = !a.prefs.match_dock;
            if a.prefs.match_dock {
                mirror_to_dock(a);
            }
            save_state(a);
            relayout(a);
            start_frames(a);
        }
        Hit::Hue(_) | Hit::Bright(_) | Hit::Dpi => {
            a.ui.drag = h;
            unsafe { SetCapture(a.flyout) };
            apply_drag(a, h, x);
        }
        Hit::BatteryCard => go(a, Page::Battery),
        Hit::Gear => go(a, Page::Settings),
        Hit::Back => go(a, Page::Home),
        Hit::Pref(Pref::Autostart) => {
            set_autostart(!a.prefs.autostart);
            a.prefs.autostart = autostart_enabled();
            a.ui.flip(h, a.prefs.autostart);
            start_frames(a);
        }
        Hit::Pref(Pref::Notifications) => {
            a.prefs.notifications = !a.prefs.notifications;
            a.ui.flip(h, a.prefs.notifications);
            save_state(a);
            start_frames(a);
        }
        Hit::Seg(seg, i) => {
            match seg {
                Seg::Tab => {
                    a.ui.set_tab(i);
                    relayout(a);
                    if i == 1 {
                        // Fresh DPI / polling values from the mouse.
                        let _ = a.tx.send(Cmd::FlyoutOpen(true));
                    }
                    start_frames(a);
                    return;
                }
                Seg::Range => {
                    a.ui.week = i == 1;
                    redraw(a);
                    return;
                }
                Seg::Stage => {
                    if let Some(mut p) = perf(a) {
                        if i < p.stages.count {
                            p.stages.active = i;
                            let _ = a.tx.send(Cmd::Dpi(p.stages));
                            a.shared.lock().unwrap().perf = Some(p);
                        }
                    }
                    redraw(a);
                    return;
                }
                Seg::Poll => {
                    let _ = a.tx.send(Cmd::PollRate(POLL_RATES[i]));
                    redraw(a);
                    return;
                }
                Seg::Saver => {
                    a.prefs.saver = SAVER_OPTIONS[i];
                    let _ = a.tx.send(Cmd::Saver(a.prefs.saver));
                }
                Seg::Low => {
                    a.prefs.low = LOW_OPTIONS[i];
                    let _ = a.tx.send(Cmd::LowThreshold(a.prefs.low));
                    refresh_tray(a);
                }
                Seg::Sleep => {
                    let _ = a.tx.send(Cmd::IdleTime(SLEEP_OPTIONS[i]));
                    a.shared.lock().unwrap().idle_secs = Some(SLEEP_OPTIONS[i]);
                }
                Seg::Accent => {
                    a.prefs.razer_accent = i == 1;
                    a.theme = Theme::new(a.theme.dark, a.backdrop, a.prefs.razer_accent);
                }
                Seg::Tray => {
                    a.prefs.tray_battery = i == 1;
                    refresh_tray(a);
                }
            }
            save_state(a);
            redraw(a);
        }
        Hit::GitHub => {
            hide_flyout(a);
            open_url(REPO_URL);
        }
        Hit::Quit => unsafe {
            DestroyWindow(a.main);
        },
        Hit::None => {}
    }
}

// ------------------------------------------------------------------ keyboard

/// Tab / Shift+Tab / Enter / Space / arrows. Returns true if handled.
fn on_key(a: &mut App, vk: u16) -> bool {
    let Some(l) = &a.layout else { return false };
    if !a.ui.page_tw.done() {
        return true;
    }
    let st = a.shared.lock().unwrap().clone();
    let stops = flyout::stops(l, &view(a, &st));
    if stops.is_empty() {
        return false;
    }
    let cur = a.ui.focus.and_then(|f| stops.iter().position(|s| s.hit == f));
    let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
    let n = stops.len();
    match vk {
        VK_TAB => {
            let next = match (cur, shift) {
                (None, false) => 0,
                (None, true) => n - 1,
                (Some(i), false) => (i + 1) % n,
                (Some(i), true) => (i + n - 1) % n,
            };
            a.ui.focus = Some(stops[next].hit);
            a.ui.show_focus = true;
            a11y::notify_focus(a.flyout, next);
            redraw(a);
            true
        }
        VK_RETURN | VK_SPACE => {
            let Some(i) = cur else { return false };
            if matches!(stops[i].kind, Kind::Button | Kind::Toggle(_)) {
                let h = stops[i].hit;
                click(a, h, 0.0);
                after_key(a, i, h);
            }
            true
        }
        VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => {
            let Some(i) = cur else { return false };
            let d: i32 = if vk == VK_LEFT || vk == VK_DOWN { -1 } else { 1 };
            let h = stops[i].hit;
            match &stops[i].kind {
                Kind::Group { selected, names } => {
                    let k = names.len() as i32;
                    let j = match selected {
                        Some(s) => (*s as i32 + d).clamp(0, k - 1),
                        None => 0,
                    } as usize;
                    if Some(j) != *selected {
                        click(a, h.with_index(j), 0.0);
                    }
                }
                Kind::Slider(_) => nudge(a, h, d),
                _ => return false,
            }
            after_key(a, i, h);
            true
        }
        _ => false,
    }
}

/// After a keyboard action: keep focus on the same control (pages may have
/// changed) and tell screen readers what changed.
fn after_key(a: &mut App, i: usize, h: Hit) {
    if a.ui.page_tw.done() {
        a.ui.focus = Some(h.key());
        a.ui.show_focus = true;
        a11y::notify_value(a.flyout, i);
    } else {
        // Moved to another page: focus its first control (Back).
        a.ui.focus = Some(if a.ui.page == Page::Home { Hit::BatteryCard } else { Hit::Back });
        a.ui.show_focus = true;
    }
    redraw(a);
}

/// Arrow keys / mouse wheel on a slider.
fn nudge(a: &mut App, h: Hit, d: i32) {
    match h {
        Hit::Bright(t) => {
            if let Some(l) = current_light(a, t) {
                let np = (raw_to_pct(l.brightness) as i32 + d * 5).clamp(0, 100) as u8;
                set_light(a, t, None, Some(pct_to_raw(np)));
            }
        }
        Hit::Hue(t) => {
            let hue = current_light(a, t).and_then(|l| flyout::effect_rgb(l.effect)).map_or(0.0, |c| gfx::to_hsv(c).0);
            let nh = (hue + 10.0 * d as f32).rem_euclid(360.0);
            let e = in_mode(a, t, gfx::hsv(nh, 1.0, 1.0));
            set_light(a, t, Some(e), None);
        }
        Hit::Dpi => {
            if let Some(p) = perf(a) {
                let cur = p.stages.dpi[p.stages.active.min(4)] as i32;
                set_dpi(a, (cur + d * 50).clamp(DPI_MIN as i32, DPI_MAX as i32) as u16);
            }
        }
        _ => {}
    }
}

fn update_tooltip(a: &App, hit: Hit) {
    if a.tip.is_null() {
        return;
    }
    unsafe {
        use windows_sys::Win32::UI::Controls::TTTOOLINFOW;
        let mut ti: TTTOOLINFOW = std::mem::zeroed();
        ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
        ti.hwnd = a.flyout;
        ti.uId = 1;
        SendMessageW(a.tip, 0x0433 /*TTM_DELTOOLW*/, 0, &ti as *const _ as LPARAM);
        let (Some(text), Some(l)) = (flyout::tooltip(hit), &a.layout) else { return };
        let Some(r) = flyout::hit_rect(l, hit) else { return };
        let mut w = wide(text);
        ti.uFlags = 0x0010; // TTF_SUBCLASS
        ti.rect = RECT { left: r.x as i32, top: r.y as i32, right: (r.x + r.w) as i32, bottom: (r.y + r.h) as i32 };
        ti.lpszText = w.as_mut_ptr();
        SendMessageW(a.tip, 0x0432 /*TTM_ADDTOOLW*/, 0, &ti as *const _ as LPARAM);
    }
}

fn hit_at(a: &App, x: f32, y: f32) -> Hit {
    match &a.layout {
        Some(l) => flyout::hit(l, &a.ui, x, y, &a.shared.lock().unwrap()),
        None => Hit::None,
    }
}

unsafe extern "system" fn flyout_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let a = app();
    match msg {
        WM_PAINT => {
            paint_flyout(a, hwnd);
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_ACTIVATE => {
            // The grace period ignores the spurious deactivation Windows sends
            // when the flyout was opened without foreground rights.
            if (wp & 0xFFFF) as u32 == WA_INACTIVE && !a.menu_open && a.shown_at.elapsed().as_millis() > 400 {
                hide_flyout(a);
            }
            return 0;
        }
        WM_KEYDOWN if wp as u16 == VK_ESCAPE => {
            if a.ui.page != Page::Home {
                go(a, Page::Home);
            } else {
                hide_flyout(a);
            }
            return 0;
        }
        WM_KEYDOWN => {
            if on_key(a, wp as u16) {
                return 0;
            }
        }
        WM_GETDLGCODE => return 0x0004 | 0x0001 | 0x0002, // DLGC_WANTALLKEYS | WANTARROWS | WANTTAB
        WM_GETOBJECT => {
            if let Some(r) = a11y::get_object(hwnd, wp, lp) {
                return r;
            }
        }
        WM_TIMER if wp == TIMER_FRAME => {
            if !a.open_tw.done() || a.open_y.0 != a.open_y.1 {
                let v = a.open_tw.value();
                let y = a.open_y.0 as f32 + (a.open_y.1 - a.open_y.0) as f32 * v;
                let mut r: RECT = std::mem::zeroed();
                GetWindowRect(hwnd, &mut r);
                SetWindowPos(hwnd, null_mut(), r.left, y.round() as i32, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                if a.open_tw.done() {
                    a.open_y.0 = a.open_y.1;
                }
            }
            redraw(a);
            if a.open_tw.done() && !a.ui.animating() {
                KillTimer(hwnd, TIMER_FRAME);
                a.frame_timer = false;
                fit_window(a); // shrink to the page we landed on
            }
            return 0;
        }
        WM_TIMER if wp == TIMER_TICK => {
            redraw(a); // keeps "updated N min ago" fresh
            return 0;
        }
        WM_MOUSEMOVE => {
            let (x, y) = (lo(lp) as f32, hi(lp) as f32);
            if a.ui.drag != Hit::None {
                let d = a.ui.drag;
                apply_drag(a, d, x);
                return 0;
            }
            let h = hit_at(a, x, y);
            if h != a.ui.hover {
                a.ui.hover = h;
                update_tooltip(a, h);
                redraw(a);
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tme);
            }
            return 0;
        }
        WM_MOUSELEAVE => {
            if a.ui.hover != Hit::None {
                a.ui.hover = Hit::None;
                redraw(a);
            }
            return 0;
        }
        WM_SETCURSOR => {
            let hand = a.ui.hover != Hit::None || a.ui.drag != Hit::None;
            SetCursor(LoadCursorW(null_mut(), if hand { IDC_HAND } else { IDC_ARROW }));
            return 1;
        }
        WM_LBUTTONDOWN => {
            let (x, y) = (lo(lp) as f32, hi(lp) as f32);
            let h = hit_at(a, x, y);
            if a.ui.show_focus {
                a.ui.show_focus = false;
                redraw(a);
            }
            if h != Hit::None {
                a.ui.focus = Some(h.key());
            }
            click(a, h, x);
            return 0;
        }
        WM_LBUTTONUP => {
            if a.ui.drag != Hit::None {
                a.ui.drag = Hit::None;
                ReleaseCapture();
                redraw(a);
            }
            return 0;
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp >> 16) & 0xFFFF) as u16 as i16 as i32;
            if let h @ (Hit::Bright(_) | Hit::Dpi | Hit::Hue(_)) = a.ui.hover {
                nudge(a, h, delta.signum());
            }
            return 0;
        }
        WM_RBUTTONUP => {
            show_menu(a, hwnd);
            return 0;
        }
        WM_DPICHANGED => {
            hide_flyout(a);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

// ------------------------------------------------------------------ main window

fn on_state(a: &mut App) {
    let events = std::mem::take(&mut a.shared.lock().unwrap().events);
    for e in events {
        match e {
            Event::Docked(p) => notify(a, "Charging on dock", &format!("Your Viper Ultimate is charging · {p}%")),
            Event::FullyCharged => notify(a, "Fully charged", "Your Viper Ultimate is at 100%."),
            Event::Low(p) => notify(a, &format!("Mouse battery low · {p}%"), "Place your Viper Ultimate on the dock to charge it."),
        }
    }
    let st = a.shared.lock().unwrap().clone();
    if let (Some(pct), Link::Wired | Link::Wireless) = (st.battery, st.link) {
        a.history.record(Sample { t: worker::now_unix(), pct, charging: st.charging });
    }
    refresh_tray(a);
    relayout(a);
    redraw(a);
    let b = st.battery;
    if b != a.last_saved_battery {
        a.last_saved_battery = b;
        save_state(a);
    }
}

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if APP.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let a = app();
    if msg == a.taskbar_created && msg != 0 {
        tray_add(a);
        return 0;
    }
    match msg {
        WM_APP_TRAY => {
            match (lp & 0xFFFF) as u32 {
                NIN_SELECT_ | NIN_KEYSELECT_ => {
                    if a.flyout.is_null() && a.hidden_at.elapsed().as_millis() > 250 {
                        show_flyout(a, Page::Home);
                    }
                }
                WM_CONTEXTMENU => {
                    hide_flyout(a);
                    show_menu(a, hwnd);
                }
                _ => {}
            }
            return 0;
        }
        WM_APP_SHOW => {
            show_flyout(a, Page::Home);
            return 0;
        }
        WM_APP_STATE => {
            on_state(a);
            return 0;
        }
        WM_DEVICECHANGE => {
            SetTimer(hwnd, TIMER_RESCAN, 800, None); // debounce bursts
            return 1;
        }
        WM_POWERBROADCAST => {
            if wp == PBT_APMRESUMEAUTOMATIC as usize {
                SetTimer(hwnd, TIMER_RESCAN, 3000, None);
            } else if wp == PBT_POWERSETTINGCHANGE as usize && lp != 0 {
                let ps = &*(lp as *const POWERBROADCAST_SETTING);
                if same_guid(&ps.PowerSetting, &GUID_CONSOLE_DISPLAY_STATE) {
                    // 0 = off, 1 = on, 2 = dimmed
                    let _ = a.tx.send(Cmd::Pause(ps.Data[0] == 0));
                }
            }
            return 1;
        }
        WM_TIMER if wp == TIMER_RESCAN => {
            KillTimer(hwnd, TIMER_RESCAN);
            let _ = a.tx.send(Cmd::Rescan);
            return 0;
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            set_menu_theme(theme::apps_dark());
            a.icon_key = None;
            refresh_tray(a);
            if !a.flyout.is_null() {
                hide_flyout(a);
            }
            return 0;
        }
        WM_DESTROY => {
            let nid = tray_data(a);
            Shell_NotifyIconW(NIM_DELETE, &nid);
            save_state(a);
            let _ = a.tx.send(Cmd::Quit);
            PostQuitMessage(0);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

fn same_guid(a: &windows_sys::core::GUID, b: &windows_sys::core::GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

fn register_class(name: &str, proc_: WNDPROC) {
    unsafe {
        let n = wide(name);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: proc_,
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: GetModuleHandleW(null()),
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: n.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        // Developer tools: render the docs screenshots / the app icon.
        Some("--screenshots") => {
            shots::render_all(args.get(2).map_or("docs", |s| s.as_str()));
            return;
        }
        Some("--make-icon") => {
            icon::write_ico(args.get(2).map_or("app.ico", |s| s.as_str()));
            return;
        }
        _ => {}
    }
    unsafe {
        // Single instance: a second launch just opens the existing flyout.
        let mname = wide("Local\\ViperCompanion.SingleInstance");
        CreateMutexW(null(), 1, mname.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let cls = wide(MAIN_CLASS);
            let w = FindWindowW(cls.as_ptr(), null());
            if !w.is_null() {
                AllowSetForegroundWindow(ASFW_ANY);
                PostMessageW(w, WM_APP_SHOW, 0, 0);
            }
            return;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    set_efficiency(true);
    set_menu_theme(theme::apps_dark());

    let cfg = Config::load();
    let mut init = State::new(cfg.get::<i32>("battery", -1).try_into().ok(), cfg.get("battery_at", 0u64));
    init.mouse_light.value = load_light(&cfg, "mouse");
    init.dock_light.value = load_light(&cfg, "dock");
    init.idle_secs = Some(cfg.get("idle_secs", 0u16)).filter(|t| (60..=900).contains(t));
    let shared = Arc::new(Mutex::new(init));
    let (tx, rx) = channel();

    register_class(MAIN_CLASS, Some(main_proc));
    register_class(FLYOUT_CLASS, Some(flyout_proc));

    let main = unsafe {
        let n = wide(MAIN_CLASS);
        // A hidden top-level window (not message-only) so that we receive
        // WM_DEVICECHANGE / WM_SETTINGCHANGE broadcasts.
        CreateWindowExW(WS_EX_TOOLWINDOW, n.as_ptr(), n.as_ptr(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), GetModuleHandleW(null()), null())
    };
    unsafe {
        RegisterPowerSettingNotification(main as HANDLE, &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
    }
    let tb = wide("TaskbarCreated");
    let prefs = Prefs {
        autostart: autostart_enabled(),
        notifications: cfg.get("notifications", 1u8) != 0,
        low: cfg.get("low_threshold", 20u8),
        razer_accent: cfg.get("razer_accent", 0u8) != 0,
        tray_battery: cfg.get("tray_battery", 0u8) != 0,
        saver: SAVER_OPTIONS.get(cfg.get("saver", 0u8) as usize).copied().unwrap_or(Saver::Never),
        match_dock: cfg.get("match_dock", 0u8) != 0,
    };
    let last_on = [
        effect_from_str(&cfg.get::<String>("mouse_last_on", String::new())).unwrap_or(DEFAULT_ON),
        effect_from_str(&cfg.get::<String>("dock_last_on", String::new())).unwrap_or(DEFAULT_ON),
    ];
    let app_box = Box::new(App {
        main,
        flyout: null_mut(),
        shared: shared.clone(),
        tx,
        cfg,
        icon: null_mut(),
        icon_key: None,
        taskbar_created: unsafe { RegisterWindowMessageW(tb.as_ptr()) },
        ui: Ui::new(),
        layout: None,
        theme: Theme::new(true, true, false),
        backdrop: true,
        prefs,
        last_on,
        hidden_at: Instant::now() - std::time::Duration::from_secs(1),
        shown_at: Instant::now(),
        menu_open: false,
        open_tw: Tween::idle(1.0),
        open_y: (0, 0),
        frame_timer: false,
        tip: null_mut(),
        last_saved_battery: None,
        gdip: None,
        history: History::load(worker::now_unix()),
    });
    unsafe { APP = Box::into_raw(app_box) };
    a11y::set_provider(unsafe { APP } as *mut dyn a11y::Provider);
    tray_add(app());

    let hwnd_val = main as isize;
    let mut w = worker::Worker::new(
        shared,
        Box::new(move || unsafe {
            PostMessageW(hwnd_val as HWND, WM_APP_STATE, 0, 0);
        }),
    );
    w.low_threshold = prefs.low;
    w.saver = prefs.saver;
    let worker = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || w.run(rx)).ok();

    trim_memory();
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if let Some(h) = worker {
        let _ = h.join();
    }
}
