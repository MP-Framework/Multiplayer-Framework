//! Local diagnostics only. No world access, effect callback or movement output.
//! Pulse = main's existing successful native dispatch, not a proposed write.
use std::collections::VecDeque;
use std::sync::{Mutex, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};
use larp_mod_api::Guid;

static ACTIVE: AtomicBool = AtomicBool::new(false);
static RUN: Mutex<Option<Run>> = Mutex::new(None);
const STAGES: &[&str] = &["wake", "carry", "place"];
const CHECK: Duration = Duration::from_millis(120);

#[derive(Clone, Copy)]
pub(crate) struct Sample {
    pub now: Instant,
    pub body: Guid,
    pub fresh: bool,
    pub protected: bool,
    pub grounded: bool,
    pub brake: Option<bool>,
    pub speed: Option<f32>,
    pub owner: f32,
    pub gap: f32,
    pub pulse: bool,
}

#[derive(Default)]
struct Track {
    far: Option<Instant>,
    reported: bool,
    misses: u8,
    pending: Option<Instant>,
    last: Option<Instant>,
}

#[derive(Default)]
struct Run {
    enabled: [bool; 3],
    tracks: VecDeque<(Guid, Track)>,
    recent: VecDeque<String>,
    seen: u64,
    rejected: u64,
    pulses: u64,
    checked: u64,
    stalled: u64,
    candidates: [u64; 3],
}

impl Run {
    fn status(&self) -> String {
        let mut s = String::from("street SHADOW writes=0");
        for (i, name) in STAGES.iter().enumerate() {
            s.push_str(&format!(" {name}={} candidates={}", if self.enabled[i] { "on" } else { "off" }, self.candidates[i]));
        }
        let n = self.seen;
        s.push_str(&format!(" frames_by_car={n} filtered={} baseline_pulses={} checks={} still={} missing: lease={n} lifecycle={n} all_seats={n} attached={n} nearby={n} swept_collision={n}",
            self.rejected, self.pulses, self.checked, self.stalled));
        s
    }

    fn note(&mut self, i: usize, x: Sample) {
        if !self.enabled[i] { return; }
        self.candidates[i] += 1;
        if self.recent.len() == 20 { self.recent.pop_front(); }
        self.recent.push_back(format!("sample={} stage={} gap_m={:.1} speed_mps={:.1} owner_mps={:.1} people=unknown blocked",
            self.seen, STAGES[i], x.gap, x.speed.unwrap_or(-1.0), x.owner));
    }

    fn sample(&mut self, x: Sample) {
        if !self.enabled.contains(&true) { return; }
        self.seen += 1;
        let mut t = self.tracks.iter().position(|(g, _)| *g == x.body)
            .and_then(|i| self.tracks.remove(i)).map(|(_, t)| t).unwrap_or_default();
        if x.pulse { self.pulses += 1; }
        if x.body == Guid::NONE || !x.fresh || x.protected || !x.grounded || x.brake != Some(false)
            || !x.gap.is_finite() || x.gap < 0.0 || !x.owner.is_finite() || x.owner <= 1.0
            || !x.speed.is_some_and(|v| v.is_finite() && v >= 0.0) {
            self.rejected += 1;
            return;
        }
        if t.last.is_some_and(|last| x.now <= last || x.now.duration_since(last) > Duration::from_millis(250)) {
            t = Track::default();
        }
        t.last = Some(x.now);
        let still = x.speed.is_some_and(|v| v < 0.3);
        if !still { t.misses = 0; }
        if let Some(at) = t.pending && x.now.saturating_duration_since(at) >= CHECK {
            t.pending = None;
            self.checked += 1;
            if still {
                self.stalled += 1;
                t.misses = t.misses.saturating_add(1);
                if t.misses == 2 { self.note(1, x); }
            }
        }
        if x.pulse { t.pending = Some(x.now); }
        if still { self.note(0, x); }
        // Horizontal separation only. Not proof of longitudinal lag.
        if x.gap > 12.0 {
            let since = *t.far.get_or_insert(x.now);
            if !t.reported && x.now.saturating_duration_since(since) >= Duration::from_secs(1) {
                self.note(2, x);
                t.reported = true;
            }
        } else {
            t.far = None;
            t.reported = false;
        }
        if self.tracks.len() == 64 { self.tracks.pop_front(); }
        self.tracks.push_back((x.body, t));
    }
}

pub(crate) fn active() -> bool { ACTIVE.load(Ordering::Relaxed) }

pub(crate) fn observe(x: Sample) {
    if let Ok(mut lock) = RUN.lock() && let Some(run) = lock.as_mut() { run.sample(x); }
}

// Called by the local console UI, not the shared mod command dispatcher.
pub(crate) fn local(line: &str) -> Option<String> {
    let mut words = line.split_whitespace();
    if words.clone().next() == Some("mod") {
        words.next();
        if words.next() != Some("sixm") { return None; }
    }
    if words.next() != Some("street") { return None; }
    let Ok(mut lock) = RUN.lock() else { return Some("street unavailable".into()); };
    let r = lock.get_or_insert_with(Run::default);
    let Some(stage) = words.next() else { return Some(r.status()); };
    if stage == "recent" && words.clone().next().is_none() {
        return Some(format!("SHADOW only; no writes. {}", r.recent.iter().cloned().collect::<Vec<_>>().join(" | ")));
    }
    let Some(i) = STAGES.iter().position(|s| *s == stage) else { return Some(r.status()); };
    let on = match (words.next(), words.next()) {
        (Some("on"), None) => true,
        (Some("off"), None) => false,
        _ => return Some("street <stage> on|off".into()),
    };
    if r.enabled[i] != on {
        let mut enabled = r.enabled;
        enabled[i] = on;
        *r = Run { enabled, ..Run::default() };
        ACTIVE.store(enabled.contains(&true), Ordering::Relaxed);
    }
    Some(r.status())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(now: Instant) -> Sample {
        Sample { now, body: Guid { low: 1, high: 1 }, fresh: true, protected: false,
            grounded: true, brake: Some(false), speed: Some(0.0), owner: 5.0, gap: 13.0, pulse: true }
    }
    #[test]
    fn all_off_is_inert_even_on_a_pulse() {
        let mut r = Run::default();
        r.sample(row(Instant::now()));
        assert_eq!(r.seen, 0);
        assert!(r.recent.is_empty() && r.tracks.is_empty());
        assert_eq!(r.candidates, [0; 3]);
    }
    #[test]
    fn carry_needs_two_observed_stalls_even_with_wake_off() {
        let mut r = Run::default();
        r.enabled[1] = true;
        let mut x = row(Instant::now());
        r.sample(x);
        x.now += CHECK;
        r.sample(x);
        assert_eq!(r.candidates, [0; 3]);
        x.now += CHECK;
        x.pulse = false;
        r.sample(x);
        assert_eq!(r.candidates, [0, 1, 0]);
    }
    #[test]
    fn place_once_per_continuous_episode_not_at_twelve() {
        let mut r = Run::default();
        r.enabled[2] = true;
        let mut x = row(Instant::now());
        x.pulse = false;
        for (gap, expected) in [(12.0, 0), (13.0, 1), (13.0, 1), (12.0, 1), (13.0, 2)] {
            x.gap = gap;
            for _ in 0..6 {
                r.sample(x);
                x.now += Duration::from_millis(200);
            }
            assert_eq!(r.candidates[2], expected);
        }
        assert_eq!(r.candidates, [0, 0, 2]);
    }
    #[test]
    fn only_dispatched_pulses_age_into_checks() {
        let mut r = Run::default();
        r.enabled[0] = true;
        let mut x = row(Instant::now());
        r.sample(x);
        x.pulse = false;
        for ms in [119, 1, 120] {
            x.now += Duration::from_millis(ms);
            r.sample(x);
            if ms == 119 { assert_eq!(r.checked, 0); }
        }
        assert_eq!((r.checked, r.stalled), (1, 1));
        x.brake = None;
        r.sample(x);
        assert!(r.tracks.is_empty());
    }
}
