//! Background thread that owns every HID handle. The UI thread never touches
//! the hardware; it sends `Cmd`s and is woken with a posted message when the
//! shared state changes. Between polls the thread is fully blocked (0% CPU).

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use viper_companion::device::*;
use viper_companion::protocol::{Error, VARSTORE};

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
    Quit,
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
                            }
                        }
                    }
                }
                self.apply_lighting();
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
                        if let Ok(l) = m.lighting() {
                            self.mouse_light_known = true;
                            self.edit(|s| {
                                if !s.mouse_light.pending && !s.mouse_light.busy {
                                    s.mouse_light.value = Some(l)
                                }
                            });
                        }
                    }
                }
                Err(Error::Io) => {
                    lost = true;
                    self.edit(|s| s.link = Link::Absent);
                    changed = true;
                }
                Err(_) => {
                    // Receiver present but mouse asleep / off / out of range.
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
        if changed {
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
