//! Battery history (last 7 days) and time-left / time-to-full estimates.
//!
//! Stored as tiny CSV lines in %APPDATA%\ViperCompanion\battery.csv. A line is
//! written only when the level or charging state changes (plus a heartbeat
//! every 30 minutes), so this costs a few hundred bytes a day.
//!
//! Time to full comes from a learned charge curve (charge.csv, 10 lines): how
//! many seconds each 1% takes in every 10% band. Batteries charge fast at
//! first and slow down near the top, so a straight line would be wrong. The
//! curve is a running average that slowly forgets old charges, so it follows
//! the battery as it ages. No estimate is shown until every band still to go
//! has been seen charging.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

pub const WEEK: u64 = 7 * 86400;
const HEARTBEAT: u64 = 30 * 60;
/// Readings further apart than this are treated as a gap (PC off, mouse away).
pub const GAP: u64 = 3 * 3600;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub t: u64,
    pub pct: u8,
    pub charging: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Estimate {
    /// Seconds of use left on battery.
    Left(u64),
    /// Seconds until fully charged.
    Full(u64),
    Charged,
}

const BANDS: usize = 10;
/// Weight an older reading keeps for every 1% charged since in its band: it
/// counts half after about 7 charges, so the curve follows the battery as it
/// ages without jumping around after one odd charge.
const FORGET: f64 = 0.99;
/// Charging readings further apart than this aren't learned from: the mouse
/// was probably lifted off the dock or the PC slept. Heartbeat is 30 min.
const LEARN_GAP: u64 = 45 * 60;
/// A band is trusted once it has seen this many % of charging.
const TRUST: f64 = 4.0;

/// Learned charge curve: decayed seconds and % gained per 10% band.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChargeCurve {
    secs: [f64; BANDS],
    gained: [f64; BANDS],
}

impl ChargeCurve {
    /// Learn from one step `a -> b` of a charge. `prev` is the reading before
    /// `a`: the first step after docking is skipped, because the reported
    /// level jumps when the charger connects.
    fn learn(&mut self, prev: Sample, a: Sample, b: Sample) -> bool {
        let Some((band, secs, gained)) = Self::step(prev, a, b) else { return false };
        let keep = FORGET.powf(gained);
        self.secs[band] = self.secs[band] * keep + secs;
        self.gained[band] = self.gained[band] * keep + gained;
        true
    }

    /// Exact inverse of `learn`, to see the curve as it was before a charge.
    fn unlearn(&mut self, prev: Sample, a: Sample, b: Sample) {
        let Some((band, secs, gained)) = Self::step(prev, a, b) else { return };
        let keep = FORGET.powf(gained);
        self.secs[band] = ((self.secs[band] - secs) / keep).max(0.0);
        self.gained[band] = ((self.gained[band] - gained) / keep).max(0.0);
    }

    /// (band, seconds, % gained) of a step worth learning from.
    fn step(prev: Sample, a: Sample, b: Sample) -> Option<(usize, f64, f64)> {
        if !(prev.charging && a.charging && b.charging) || a.pct >= 100 || b.pct < a.pct {
            return None;
        }
        if a.t <= prev.t || b.t <= a.t || a.t - prev.t > LEARN_GAP || b.t - a.t > LEARN_GAP {
            return None;
        }
        Some(((a.pct / 10) as usize, (b.t - a.t) as f64, (b.pct - a.pct) as f64))
    }

    /// Seconds per 1% at this level, once the band is trusted.
    fn secs_per_pct(&self, pct: u8) -> Option<f64> {
        let b = (pct.min(99) / 10) as usize;
        (self.gained[b] >= TRUST && self.secs[b] > 0.0).then(|| self.secs[b] / self.gained[b])
    }

    fn parse(text: &str) -> ChargeCurve {
        let mut c = ChargeCurve::default();
        for (i, line) in text.lines().take(BANDS).enumerate() {
            let mut it = line.split(',').map(|x| x.trim().parse::<f64>());
            if let (Some(Ok(s)), Some(Ok(g))) = (it.next(), it.next()) {
                if s.is_finite() && g.is_finite() && s >= 0.0 && g >= 0.0 {
                    c.secs[i] = s;
                    c.gained[i] = g;
                }
            }
        }
        c
    }

    fn to_text(&self) -> String {
        (0..BANDS).map(|i| format!("{:.0},{:.2}\n", self.secs[i], self.gained[i])).collect()
    }
}

pub struct History {
    pub samples: Vec<Sample>,
    pub curve: ChargeCurve,
    path: Option<PathBuf>,
    curve_path: Option<PathBuf>,
}

fn file(name: &str) -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    let dir = PathBuf::from(base).join("ViperCompanion");
    let _ = fs::create_dir_all(&dir);
    Some(dir.join(name))
}

impl History {
    pub fn empty() -> History {
        History { samples: Vec::new(), curve: ChargeCurve::default(), path: None, curve_path: None }
    }

    pub fn load(now: u64) -> History {
        let path = file("battery.csv");
        let curve_path = file("charge.csv");
        let mut samples = Vec::new();
        if let Some(text) = path.as_ref().and_then(|p| fs::read_to_string(p).ok()) {
            for line in text.lines() {
                let mut it = line.split(',');
                let (Some(t), Some(p), Some(c)) = (it.next(), it.next(), it.next()) else { continue };
                if let (Ok(t), Ok(pct)) = (t.parse::<u64>(), p.parse::<u8>()) {
                    if t + WEEK >= now && t <= now + 60 && pct <= 100 {
                        samples.push(Sample { t, pct, charging: c == "1" });
                    }
                }
            }
        }
        samples.sort_by_key(|s| s.t);
        let saved = curve_path.as_ref().and_then(|p| fs::read_to_string(p).ok());
        let mut h = History { samples, curve: ChargeCurve::default(), path, curve_path };
        match saved {
            Some(text) => h.curve = ChargeCurve::parse(&text),
            // First run of this version: learn from the week we already have.
            None => {
                h.relearn();
                h.save_curve();
            }
        }
        h.rewrite();
        h
    }

    /// Rebuild the charge curve from the stored readings.
    pub fn relearn(&mut self) {
        let mut c = ChargeCurve::default();
        for w in self.samples.windows(3) {
            c.learn(w[0], w[1], w[2]);
        }
        self.curve = c;
    }

    fn save_curve(&self) {
        if let Some(p) = &self.curve_path {
            let _ = fs::write(p, self.curve.to_text());
        }
    }

    fn rewrite(&self) {
        let Some(p) = &self.path else { return };
        let mut out = String::with_capacity(self.samples.len() * 16);
        for s in &self.samples {
            out.push_str(&format!("{},{},{}\n", s.t, s.pct, s.charging as u8));
        }
        let _ = fs::write(p, out);
    }

    /// Record a reading. Returns true if it was stored.
    pub fn record(&mut self, s: Sample) -> bool {
        if let Some(last) = self.samples.last() {
            if s.t < last.t {
                return false;
            }
            if last.pct == s.pct && last.charging == s.charging && s.t - last.t < HEARTBEAT {
                return false;
            }
        }
        let n = self.samples.len();
        if n >= 2 && self.curve.learn(self.samples[n - 2], self.samples[n - 1], s) {
            self.save_curve();
        }
        self.samples.push(s);
        // Drop old points; rewrite the file only once a day's worth is stale.
        let cutoff = s.t.saturating_sub(WEEK);
        if self.samples.first().map_or(false, |f| f.t + 86400 < cutoff) {
            self.samples.retain(|x| x.t >= cutoff);
            self.rewrite();
        } else if let Some(p) = &self.path {
            if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(p) {
                let _ = writeln!(f, "{},{},{}", s.t, s.pct, s.charging as u8);
            }
        }
        true
    }

    /// Estimate from the latest stretch of readings in the current state,
    /// falling back to the average discharge rate of the past week. While
    /// charging, uses the learned charge curve (see the module docs).
    pub fn estimate(&self, now: u64) -> Option<Estimate> {
        let last = *self.samples.last()?;
        if last.charging && last.pct >= 100 {
            return Some(Estimate::Charged);
        }
        // Current continuous segment (same charging state, no big gaps).
        let mut seg: Vec<Sample> = vec![last];
        for w in self.samples.windows(2).rev() {
            let (a, b) = (w[0], w[1]);
            if a.charging != last.charging || b.t - a.t > GAP || last.t - a.t > 2 * 86400 {
                break;
            }
            seg.push(a);
        }
        seg.reverse();
        let span = last.t - seg[0].t;
        let change = last.pct as i32 - seg[0].pct as i32;

        if last.charging {
            return self.time_to_full(&seg, now).map(Estimate::Full);
        }

        let rate = if span >= 45 * 60 && change <= -3 {
            slope(&seg).filter(|r| *r < 0.0).map(|r| -r)
        } else {
            None
        }
        .or_else(|| self.week_drain_rate())?;
        let secs = (last.pct as f64 / rate) as u64;
        Some(Estimate::Left(secs.min(30 * 86400)))
    }

    /// Seconds until 100%, or None until the curve covers every level to go.
    fn time_to_full(&self, seg: &[Sample], now: u64) -> Option<u64> {
        let last = *seg.last()?;
        // The curve as it was before this charge, so this charge can be
        // compared with it fairly.
        let mut cur = self.curve;
        for w in seg.windows(3).rev() {
            cur.unlearn(w[0], w[1], w[2]);
        }
        let cur = if (last.pct..100).all(|p| cur.secs_per_pct(p).is_some()) {
            cur
        } else {
            // First charge that covers these levels: use what it has taught.
            self.curve
        };
        for p in last.pct..100 {
            cur.secs_per_pct(p)?;
        }
        // How this charge compares with the curve so far (cable vs dock, a
        // warm battery...). Skips the first step, like learning does, and
        // trusts it more the longer it has been charging.
        let (mut actual, mut expected, mut gained) = (0.0f64, 0.0f64, 0.0f64);
        for w in seg.windows(2).skip(1) {
            let (a, b) = (w[0], w[1]);
            if b.pct > a.pct && b.t - a.t <= LEARN_GAP {
                if let Some(spp) = cur.secs_per_pct(a.pct) {
                    actual += (b.t - a.t) as f64;
                    expected += spp * (b.pct - a.pct) as f64;
                    gained += (b.pct - a.pct) as f64;
                }
            }
        }
        let pace = if gained >= 2.0 && expected > 0.0 {
            let raw = (actual / expected).clamp(0.6, 1.6);
            1.0 + (raw - 1.0) * (gained / 6.0).min(1.0)
        } else {
            1.0
        };

        // Time already spent at the current level counts towards the next 1%.
        let reached = seg.iter().rev().take_while(|s| s.pct == last.pct).last().map_or(last.t, |s| s.t);
        let here = cur.secs_per_pct(last.pct)? * pace;
        let waited = now.saturating_sub(reached) as f64;
        let mut secs = (here - waited).max(here * 0.25);
        for p in last.pct + 1..100 {
            secs += cur.secs_per_pct(p)? * pace;
        }
        if secs > 12.0 * 3600.0 {
            return None; // something is off (charger unplugged but still reported)
        }
        // Round up so it doesn't promise too much: whole minutes, then 5 min.
        let m = (secs / 60.0).ceil() as u64;
        let m = if m > 20 { (m + 4) / 5 * 5 } else { m.max(1) };
        Some(m * 60)
    }

    /// Average % per second lost while on battery over the stored week.
    fn week_drain_rate(&self) -> Option<f64> {
        let (mut drop, mut time) = (0.0f64, 0.0f64);
        for w in self.samples.windows(2) {
            let (a, b) = (w[0], w[1]);
            if !a.charging && !b.charging && b.t - a.t <= GAP && b.pct <= a.pct {
                drop += (a.pct - b.pct) as f64;
                time += (b.t - a.t) as f64;
            }
        }
        (drop >= 5.0 && time >= 3600.0).then(|| drop / time)
    }
}

/// Least-squares slope of pct over time, in % per second.
fn slope(s: &[Sample]) -> Option<f64> {
    if s.len() < 2 {
        return None;
    }
    let t0 = s[0].t as f64;
    let n = s.len() as f64;
    let mx = s.iter().map(|x| x.t as f64 - t0).sum::<f64>() / n;
    let my = s.iter().map(|x| x.pct as f64).sum::<f64>() / n;
    let (mut num, mut den) = (0.0, 0.0);
    for x in s {
        let dx = x.t as f64 - t0 - mx;
        num += dx * (x.pct as f64 - my);
        den += dx * dx;
    }
    (den > 0.0).then(|| num / den)
}

/// "about 18 h", "about 2 days 4 h", "about 35 min".
pub fn human(secs: u64) -> String {
    let m = (secs + 59) / 60;
    if m < 60 {
        return format!("{} min", m.max(1));
    }
    let h = (secs + 1800) / 3600;
    if h < 24 {
        let hm = secs / 60;
        let (hh, mm) = (hm / 60, (hm % 60) / 10 * 10);
        return if hh < 3 && mm > 0 { format!("{hh} h {mm} min") } else { format!("{h} h") };
    }
    let d = h / 24;
    let rh = h % 24;
    let days = if d == 1 { "day" } else { "days" };
    if rh == 0 || d >= 4 {
        format!("{d} {days}")
    } else {
        format!("{d} {days} {rh} h")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(samples: &[(u64, u8, bool)]) -> History {
        let mut h = History::empty();
        h.samples = samples.iter().map(|&(t, pct, charging)| Sample { t, pct, charging }).collect();
        h.relearn();
        h
    }

    /// Seconds a 1% step takes at `pct` on a typical lithium charge: steady,
    /// then slower and slower past 80%.
    fn step_secs(pct: u8) -> u64 {
        if pct < 80 { 120 } else { 120 + (pct as u64 - 80) * 30 }
    }

    /// Readings of one charge from `from` to `to`, docked at `t`, `slow` times
    /// the typical speed. Starts with an off-dock reading, as in real life.
    fn charge(v: &mut Vec<(u64, u8, bool)>, mut t: u64, from: u8, to: u8, slow: f64) -> u64 {
        v.push((t, from, false));
        t += 60;
        v.push((t, from, true));
        for p in from..to {
            t += (step_secs(p) as f64 * slow) as u64;
            v.push((t, p + 1, true));
        }
        t
    }

    /// True time left from `pct` (just reached) to 100%.
    fn truth(pct: u8, slow: f64) -> f64 {
        (pct..100).map(|p| step_secs(p) as f64 * slow).sum()
    }

    fn full(h: &History, now: u64) -> Option<u64> {
        match h.estimate(now) {
            Some(Estimate::Full(s)) => Some(s),
            None => None,
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn discharge_estimate() {
        // 1% every 40 minutes -> 60% left is about 40 h.
        let s: Vec<_> = (0..10).map(|i| (i * 2400, 70 - i as u8, false)).collect();
        match h(&s).estimate(9 * 2400) {
            Some(Estimate::Left(secs)) => assert!((secs as i64 - 61 * 2400).abs() < 3600, "{secs}"),
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn no_charge_estimate_until_learned() {
        // First charge ever: plenty of readings, but no curve yet.
        let mut v = Vec::new();
        let t = charge(&mut v, 0, 40, 60, 1.0);
        assert_eq!(full(&h(&v), t), None);
    }

    #[test]
    fn learns_the_slow_top() {
        let mut v = Vec::new();
        let t = charge(&mut v, 0, 15, 100, 1.0);
        // Next day: docked at 50%, two steps in.
        let t = charge(&mut v, t + 86400, 50, 52, 1.0);
        let est = full(&h(&v), t).expect("estimate") as f64;
        let real = truth(52, 1.0);
        assert!((est - real).abs() / real < 0.10, "est {est} real {real}");
        // A straight line from the current speed would say about half that.
        assert!(est > 48.0 * 120.0 * 1.3);
    }

    #[test]
    fn shown_right_after_docking() {
        let mut v = Vec::new();
        let t = charge(&mut v, 0, 10, 100, 1.0);
        let t = charge(&mut v, t + 3600, 70, 70, 1.0);
        let est = full(&h(&v), t).expect("estimate") as f64;
        let real = truth(70, 1.0);
        assert!((est - real).abs() / real < 0.10, "est {est} real {real}");
    }

    #[test]
    fn adapts_to_a_slower_charge() {
        let mut v = Vec::new();
        let t = charge(&mut v, 0, 20, 100, 1.0);
        // Charging by cable while in use: 40% slower.
        let t = charge(&mut v, t + 3600, 30, 40, 1.4);
        let est = full(&h(&v), t).expect("estimate") as f64;
        let real = truth(40, 1.4);
        assert!((est - real).abs() / real < 0.12, "est {est} real {real}");
    }

    #[test]
    fn needs_every_level_still_to_go() {
        let mut v = Vec::new();
        // Only ever topped up from 75%.
        let t = charge(&mut v, 0, 75, 100, 1.0);
        let mut low = v.clone();
        let t2 = charge(&mut low, t + 3600, 40, 42, 1.0);
        assert_eq!(full(&h(&low), t2), None, "40-70% never seen");
        let t3 = charge(&mut v, t + 3600, 85, 86, 1.0);
        assert!(full(&h(&v), t3).is_some());
    }

    #[test]
    fn waiting_counts_down() {
        let mut v = Vec::new();
        let t = charge(&mut v, 0, 10, 100, 1.0);
        let t = charge(&mut v, t + 3600, 90, 92, 1.0);
        let hist = h(&v);
        let a = full(&hist, t).unwrap();
        let b = full(&hist, t + 600).unwrap();
        assert!(b < a, "{a} {b}");
    }

    #[test]
    fn ignores_the_docking_jump() {
        let mut v = Vec::new();
        let t = charge(&mut v, 0, 10, 100, 1.0);
        // Level jumps 3% the moment it's docked; must not count as fast charging.
        v.push((t + 3600, 30, false));
        v.push((t + 3630, 33, true));
        let hist = h(&v);
        let typical = hist.curve.secs_per_pct(30).unwrap();
        assert!((typical - 120.0).abs() < 5.0, "{typical}");
    }

    #[test]
    fn curve_file_roundtrip() {
        let mut v = Vec::new();
        charge(&mut v, 0, 10, 100, 1.0);
        let c = h(&v).curve;
        let back = ChargeCurve::parse(&c.to_text());
        for p in 10..100 {
            let (a, b) = (c.secs_per_pct(p).unwrap(), back.secs_per_pct(p).unwrap());
            assert!((a - b).abs() < 0.5, "{p}: {a} {b}");
        }
        assert_eq!(ChargeCurve::parse("garbage\n-1,2\n"), ChargeCurve::default());
    }

    #[test]
    fn needs_data() {
        assert_eq!(h(&[(0, 80, false), (600, 80, false)]).estimate(600), None);
        assert_eq!(h(&[(0, 100, true)]).estimate(0), Some(Estimate::Charged));
    }

    #[test]
    fn human_text() {
        assert_eq!(human(35 * 60), "35 min");
        assert_eq!(human(80 * 60), "1 h 20 min");
        assert_eq!(human(18 * 3600), "18 h");
        assert_eq!(human(52 * 3600), "2 days 4 h");
    }
}
