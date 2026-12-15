//! Background thread that owns every HID handle. The UI thread never touches
//! the hardware; it sends `Cmd`s and is woken with a posted message when the
//! shared state changes. Between polls the thread is fully blocked (0% CPU).

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use viper_companion::device::*;
use viper_companion::protocol::{Error, NOSTORE, VARSTORE};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Mouse,
    Dock,
}

pub enum Cmd {
    Effect(Target, Effect),
    Brightness(Target, u8),
    /// USB topology changed: reopen devices.
    Rescan,
    FlyoutOpen(bool),
    LowThreshold(u8),
    /// Mouse idle time before it sleeps, in seconds (60..=900).
    IdleTime(u16),
    /// Display off / on: stop all polling while nobody can see the result.
    Pause(bool),
    Dpi(DpiStages),
    PollRate(u16),
    /// When to switch the mouse lighting off to save battery.
    Saver(Saver),
    Quit,
}

/// Battery saver for the mouse lighting.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Saver {
    /// Lighting always follows your settings.
    Never,
    /// Off while the battery is at or below the low-battery level.
    Low,
    /// Only lit while charging (on the dock or by cable).
    Charging,
}

/// Sensor settings read from the mouse.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Perf {
    pub stages: DpiStages,
    /// Hz; 0 if unknown.
    pub poll_hz: u16,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Link {
    Absent,
    Asleep,
    Wireless,
    Wired,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    Docked(u8),
    FullyCharged,
    Low(u8),
}

#[derive(Clone, Default)]
pub struct LightState {
    pub value: Option<Lighting>,
    /// Waiting for the device to wake up before it can be written.
    pub pending: bool,
    /// The UI changed `value` and the write is in flight: don't let a
    /// concurrent readback overwrite it.
    pub busy: bool,
}

#[derive(Clone)]
pub struct State {
    pub link: Link,
    pub battery: Option<u8>,
    pub charging: bool,
    /// Unix seconds of the last successful battery read.
    pub battery_at: u64,
    pub firmware: Option<(u8, u8)>,
    /// Seconds of inactivity before the mouse sleeps (device setting).
    pub idle_secs: Option<u16>,
    pub mouse_light: LightState,
    pub dock_present: bool,
    pub dock_light: LightState,
    pub perf: Option<Perf>,
    /// DPI / polling-rate change waiting for the mouse to wake.
    pub perf_pending: bool,
    /// The mouse lighting is currently switched off by the battery saver.
    pub saver_active: bool,
    pub events: Vec<Event>,
    pub error: Option<String>,
}

impl State {
    pub fn new(battery: Option<u8>, battery_at: u64) -> State {
        State {
            link: Link::Absent,
            battery,
            charging: false,
            battery_at,
            firmware: None,
            idle_secs: None,
            mouse_light: LightState::default(),
            dock_present: false,
            dock_light: LightState::default(),
            perf: None,
            perf_pending: false,
            saver_active: false,
            events: Vec::new(),
            error: None,
        }
    }
}

pub fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub struct Worker {
    shared: Arc<Mutex<State>>,
    notify: Box<dyn Fn() + Send>,
    mouse: Option<Device>,
    dock: Option<Device>,
    mouse_light_known: bool,
    dock_light_known: bool,
    want_mouse: (Option<Effect>, Option<u8>),
    want_dock: (Option<Effect>, Option<u8>),
    flyout: bool,
    paused: bool,
    want_idle: Option<u16>,
    /// The idle time was read from the mouse this session (the cached value may be stale).
    idle_known: bool,
    perf_known: bool,
    want_dpi: Option<DpiStages>,
    want_poll: Option<u16>,
    pub saver: Saver,
    /// What the battery saver last applied to the mouse (None = unknown).
    saver_applied: Option<bool>,
    low_warned: u8,
    full_warned: bool,
    was_charging: Option<bool>,
    pub low_threshold: u8,
}

impl Worker {
    pub fn new(shared: Arc<Mutex<State>>, notify: Box<dyn Fn() + Send>) -> Worker {
        Worker {
            shared,
            notify,
            mouse: None,
            dock: None,
            mouse_light_known: false,
            dock_light_known: false,
            want_mouse: (None, None),
            want_dock: (None, None),
            flyout: false,
            paused: false,
            want_idle: None,
            idle_known: false,
            perf_known: false,
            want_dpi: None,
            want_poll: None,
            saver: Saver::Never,
            saver_applied: None,
            low_warned: 101,
            full_warned: false,
            was_charging: None,
            low_threshold: 20,
        }
    }

    fn edit(&self, f: impl FnOnce(&mut State)) {
        let mut s = self.shared.lock().unwrap();
        f(&mut s);
    }

    pub fn run(mut self, rx: Receiver<Cmd>) {
        self.rescan();
        self.poll(true);
        let mut next = self.interval().map(|d| Instant::now() + d);
        loop {
            // With nothing to poll (no receiver, or display off) block until a
            // command arrives: the thread then costs exactly nothing.
            let first = match next {
                None => match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => return,
                },
                Some(t) => match rx.recv_timeout(t.saturating_duration_since(Instant::now())) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
            };
            let mut refresh = false;
            if let Some(c) = first {
                // Drain everything queued so a dragged slider only sends its
                // latest value.
                let mut cmds = vec![c];
                while let Ok(c) = rx.try_recv() {
                    cmds.push(c);
                }
                for c in cmds {
                    match c {
                        Cmd::Quit => return,
                        Cmd::Effect(Target::Mouse, e) => self.want_mouse.0 = Some(e),
                        Cmd::Effect(Target::Dock, e) => self.want_dock.0 = Some(e),
                        Cmd::Brightness(Target::Mouse, b) => self.want_mouse.1 = Some(b),
                        Cmd::Brightness(Target::Dock, b) => self.want_dock.1 = Some(b),
                        Cmd::Rescan => {
                            self.rescan();
                            refresh = true;
                        }
                        Cmd::LowThreshold(t) => self.low_threshold = t,
                        Cmd::IdleTime(t) => {
                            self.want_idle = Some(t.clamp(60, 900));
                            self.idle_known = true;
                            self.edit(|s| s.idle_secs = Some(t.clamp(60, 900)));
                        }
                        Cmd::Dpi(st) => {
                            self.want_dpi = Some(st);
                            self.edit(|s| {
                                if let Some(p) = &mut s.perf {
                                    p.stages = st;
                                }
                            });
                        }
                        Cmd::PollRate(hz) => {
                            self.want_poll = Some(hz);
                            self.edit(|s| {
                                if let Some(p) = &mut s.perf {
                                    p.poll_hz = hz;
                                }
                            });
                        }
                        Cmd::Saver(v) => {
                            self.saver = v;
                            refresh = true;
                        }
                        Cmd::Pause(p) => {
                            self.paused = p;
                            refresh = !p;
                        }
                        Cmd::FlyoutOpen(o) => {
                            self.flyout = o;
                            if o {
                                // Pick up changes made by other software.
                                refresh = true;
                                self.mouse_light_known = false;
                                self.dock_light_known = false;
                                self.perf_known = false;
                            }
                        }
                    }
                }
                self.apply_lighting();
                self.apply_perf();
            }
            let due = next.map_or(false, |t| Instant::now() >= t);
            if (refresh || due) && !self.paused {
                self.poll(refresh);
            }
            if refresh || due || next.is_none() {
                next = self.interval().map(|d| Instant::now() + d);
            }
        }
    }

    /// Poll cadence. `None` = don't poll at all.
    fn interval(&self) -> Option<Duration> {
        if self.paused {
            return None;
        }
        let link = self.shared.lock().unwrap().link;
        let secs = match (self.flyout, link) {
            (true, _) => 2,
            // Fast enough to notice the mouse being docked within ~20 s.
            (_, Link::Wireless | Link::Wired) => 20,
            // Receiver answers for a sleeping mouse locally (no radio wake-up).
            (_, Link::Asleep) => 60,
            // No receiver: USB arrival is reported by WM_DEVICECHANGE.
            (_, Link::Absent) if self.dock.is_none() => return None,
            (_, Link::Absent) => 120,
        };
        Some(Duration::from_secs(secs))
    }

    fn rescan(&mut self) {
        // Prefer the cable: when plugged in, the receiver can't reach the mouse.
        let wired = Device::open(PID_VIPER_WIRED);
        let mouse = wired.or_else(|| Device::open(PID_VIPER_WIRELESS));
        if mouse.as_ref().map(|d| d.pid) != self.mouse.as_ref().map(|d| d.pid) {
            self.mouse_light_known = false;
        }
        self.mouse = mouse;
        if self.dock.is_none() {
            self.dock_light_known = false;
        }
        self.dock = Device::open(PID_MOUSE_DOCK);
        if self.mouse.is_none() {
            self.edit(|s| {
                s.link = Link::Absent;
                s.charging = false;
            });
        }
        let present = self.dock.is_some();
        self.edit(|s| s.dock_present = present);
    }

    fn poll(&mut self, force: bool) {
        if self.mouse.is_none() || self.dock.is_none() {
            self.rescan();
        }
        let mut changed = force;

        // ---- mouse ----
        if let Some(m) = self.mouse.take() {
            let mut lost = false;
            match m.battery() {
                Ok((pct, charging)) => {
                    let link = if m.pid == PID_VIPER_WIRED { Link::Wired } else { Link::Wireless };
                    let (need_fw, need_idle) = {
                        let s = self.shared.lock().unwrap();
                        (s.firmware.is_none(), !self.idle_known && self.want_idle.is_none())
                    };
                    let fw = if need_fw { m.firmware().ok() } else { None };
                    if let Some(t) = self.want_idle {
                        if m.set_idle_time(t).is_ok() {
                            self.want_idle = None;
                        }
                    }
                    let idle = if need_idle { m.idle_time().ok() } else { None };
                    let events = self.battery_events(pct, charging);
                    self.idle_known |= idle.is_some();
                    self.edit(|s| {
                        s.link = link;
                        s.battery = Some(pct);
                        s.charging = charging;
                        s.battery_at = now_unix();
                        if fw.is_some() {
                            s.firmware = fw;
                        }
                        if idle.is_some() {
                            s.idle_secs = idle;
                        }
                        s.events.extend(events);
                        s.error = None;
                    });
                    changed = true;
                    if !self.mouse_light_known {
                        if let Ok(mut l) = m.lighting() {
                            self.mouse_light_known = true;
                            let saving = self.saver_applied == Some(true);
                            self.edit(|s| {
                                if !s.mouse_light.pending && !s.mouse_light.busy {
                                    // While the saver holds the LED at 0, keep showing
                                    // the user's own brightness.
                                    if saving {
                                        if let Some(v) = s.mouse_light.value {
                                            l.brightness = v.brightness;
                                        }
                                    }
                                    s.mouse_light.value = Some(l)
                                }
                            });
                        }
                    }
                    if !self.perf_known && self.want_dpi.is_none() && self.want_poll.is_none() {
                        if let (Ok(stages), Ok(poll_hz)) = (m.dpi_stages(), m.polling_rate()) {
                            self.perf_known = true;
                            self.edit(|s| s.perf = Some(Perf { stages, poll_hz }));
                        }
                    }
                    self.apply_saver(&m, pct, charging);
                }
                Err(Error::Io) => {
                    lost = true;
                    self.edit(|s| s.link = Link::Absent);
                    changed = true;
                }
                Err(_) => {
                    // Receiver present but mouse asleep / off / out of range.
                    // A sleeping mouse may drop volatile settings: re-apply on wake.
                    self.saver_applied = None;
                    self.edit(|s| {
                        s.link = Link::Asleep;
                        s.charging = false;
                    });
                    changed = true;
                }
            }
            if !lost {
                self.mouse = Some(m);
            }
        }

        // ---- dock ----
        if let Some(d) = &self.dock {
            if !self.dock_light_known {
                match d.lighting() {
                    Ok(l) => {
                        self.dock_light_known = true;
                        self.edit(|s| {
                            if !s.dock_light.pending && !s.dock_light.busy {
                                s.dock_light.value = Some(l)
                            }
                        });
                        changed = true;
                    }
                    Err(Error::Io) => {
                        self.dock = None;
                        self.edit(|s| s.dock_present = false);
                        changed = true;
                    }
                    Err(_) => {}
                }
            }
        }

        self.apply_lighting();
        self.apply_perf();
        if changed {
            (self.notify)();
        }
    }

    /// Battery saver: hold the mouse LED at 0 (volatile, so the brightness
    /// saved on the mouse is untouched) while the chosen condition holds.
    fn apply_saver(&mut self, m: &Device, pct: u8, charging: bool) {
        let want = match self.saver {
            Saver::Never => false,
            Saver::Low => !charging && pct <= self.low_threshold,
            Saver::Charging => !charging,
        };
        if self.saver_applied == Some(want) || (self.saver_applied.is_none() && !want && self.saver == Saver::Never) {
            self.saver_applied = Some(want);
            self.edit(|s| s.saver_active = want);
            return;
        }
        let user = self.shared.lock().unwrap().mouse_light.value.map_or(255, |l| l.brightness);
        if m.set_brightness(if want { 0 } else { user }, NOSTORE).is_ok() {
            self.saver_applied = Some(want);
            self.edit(|s| s.saver_active = want);
        }
    }

    /// Push DPI / polling-rate changes (saved on the mouse).
    fn apply_perf(&mut self) {
        if self.want_dpi.is_none() && self.want_poll.is_none() {
            return;
        }
        if let Some(m) = &self.mouse {
            if let Some(st) = self.want_dpi {
                if m.set_dpi_stages(&st).is_ok() {
                    self.want_dpi = None;
                }
            }
            if let Some(hz) = self.want_poll {
                if m.set_polling_rate(hz).is_ok() {
                    self.want_poll = None;
                }
            }
        }
        let pending = self.want_dpi.is_some() || self.want_poll.is_some();
        let mut s = self.shared.lock().unwrap();
        if s.perf_pending != pending {
            s.perf_pending = pending;
            drop(s);
            (self.notify)();
        }
    }

    fn battery_events(&mut self, pct: u8, charging: bool) -> Vec<Event> {
        let mut ev = Vec::new();
        if charging {
            if self.was_charging == Some(false) {
                ev.push(Event::Docked(pct));
            }
            self.low_warned = 101;
            if pct >= 100 && !self.full_warned {
                // Only announce a transition we witnessed, not the state at launch.
                if self.was_charging.is_some() {
                    ev.push(Event::FullyCharged);
                }
                self.full_warned = true;
            }
        } else {
            self.full_warned = false;
            // Warn at the threshold and again at half of it.
            let t = self.low_threshold;
            for level in [t, t / 2] {
                if level > 0 && pct <= level && self.low_warned > level {
                    self.low_warned = level;
                    ev.push(Event::Low(pct));
                    break;
                }
            }
            if pct > t + 5 {
                self.low_warned = 101;
            }
        }
        self.was_charging = Some(charging);
        ev
    }

    /// Push requested lighting to devices. Requests for a sleeping mouse are
    /// kept and retried on every poll until it wakes.
    fn apply_lighting(&mut self) {
        let mut changed = false;
        for target in [Target::Mouse, Target::Dock] {
            let (dev, want) = match target {
                Target::Mouse => (&self.mouse, &mut self.want_mouse),
                Target::Dock => (&self.dock, &mut self.want_dock),
            };
            if want.0.is_none() && want.1.is_none() {
                continue;
            }
            if let Some(d) = dev {
                if let Some(e) = want.0 {
                    if d.set_effect(e, VARSTORE).is_ok() {
                        want.0 = None;
                    }
                }
                if let Some(b) = want.1 {
                    if d.set_brightness(b, VARSTORE).is_ok() {
                        want.1 = None;
                        // Saver active: the new level is saved, but keep the LED dark.
                        if target == Target::Mouse && self.saver_applied == Some(true) {
                            let _ = d.set_brightness(0, NOSTORE);
                        }
                    }
                }
            }
            let done = want.0.is_none() && want.1.is_none();
            let mut s = self.shared.lock().unwrap();
            let ls = match target {
                Target::Mouse => &mut s.mouse_light,
                Target::Dock => &mut s.dock_light,
            };
            if ls.pending == done {
                ls.pending = !done;
                changed = true;
            }
            if done {
                ls.busy = false;
            }
        }
        if changed {
            (self.notify)();
        }
    }
}
