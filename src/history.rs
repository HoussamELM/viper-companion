//! Battery history (last 7 days) and time-left / time-to-full estimates.
//!
//! Stored as tiny CSV lines in %APPDATA%\ViperCompanion\battery.csv. A line is
//! written only when the level or charging state changes (plus a heartbeat
//! every 30 minutes), so this costs a few hundred bytes a day.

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

pub struct History {
    pub samples: Vec<Sample>,
    path: Option<PathBuf>,
}

fn file() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    let dir = PathBuf::from(base).join("ViperCompanion");
    let _ = fs::create_dir_all(&dir);
    Some(dir.join("battery.csv"))
}

impl History {
    pub fn empty() -> History {
        History { samples: Vec::new(), path: None }
    }

    pub fn load(now: u64) -> History {
        let path = file();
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
        let h = History { samples, path };
        h.rewrite();
        h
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
    /// falling back to the average discharge rate of the past week.
    pub fn estimate(&self) -> Option<Estimate> {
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
            if span >= 10 * 60 && change >= 2 {
                let rate = slope(&seg)?; // % per second
                if rate > 0.0 {
                    return Some(Estimate::Full(((100 - last.pct) as f64 / rate) as u64));
                }
            }
            return None;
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
        History { samples: samples.iter().map(|&(t, pct, charging)| Sample { t, pct, charging }).collect(), path: None }
    }

    #[test]
    fn discharge_estimate() {
        // 1% every 40 minutes -> 60% left is about 40 h.
        let s: Vec<_> = (0..10).map(|i| (i * 2400, 70 - i as u8, false)).collect();
        match h(&s).estimate() {
            Some(Estimate::Left(secs)) => assert!((secs as i64 - 61 * 2400).abs() < 3600, "{secs}"),
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn charging_estimate() {
        let s: Vec<_> = (0..6).map(|i| (i * 120, 50 + i as u8, true)).collect();
        match h(&s).estimate() {
            Some(Estimate::Full(secs)) => assert!((secs as i64 - 45 * 120).abs() < 300, "{secs}"),
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn needs_data() {
        assert_eq!(h(&[(0, 80, false), (600, 80, false)]).estimate(), None);
        assert_eq!(h(&[(0, 100, true)]).estimate(), Some(Estimate::Charged));
    }

    #[test]
    fn human_text() {
        assert_eq!(human(35 * 60), "35 min");
        assert_eq!(human(80 * 60), "1 h 20 min");
        assert_eq!(human(18 * 3600), "18 h");
        assert_eq!(human(52 * 3600), "2 days 4 h");
    }
}
