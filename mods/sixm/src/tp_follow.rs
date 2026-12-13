//! A shared car changes place once, on the ground. Never infer altitude stages
//! from a height difference: the two roads may be at very different heights.
use std::time::{Duration, Instant};

use larp_net::PlayerState;

const JUMP: f32 = 40.0;
pub(super) const LIMIT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Seen {
    pub pos: [f32; 3],
    speed: f32,
    slow_velocity: bool,
    time: u32,
}

impl Seen {
    pub fn new(s: &PlayerState) -> Option<Self> {
        let [x, y, z] = s.velocity;
        let slow_velocity = x.hypot(y).hypot(z) < 0.5;
        (s.pos.iter().all(|v| v.is_finite() && v.abs() < 100_000.0) && s.speed.is_finite())
            .then_some(Self { pos: s.pos, speed: s.speed, slow_velocity, time: s.time })
    }

    fn standing(self) -> bool { self.speed.abs() < 0.5 && self.slow_velocity }
}

/// Allow the full interval, not just the first two seconds of a packet gap.
/// A clock reset or repeated frame is not evidence of a teleport.
pub(super) fn jumped(a: Seen, b: Seen) -> bool {
    let dt = b.time.wrapping_sub(a.time);
    if dt == 0 || dt >= 1 << 31 { return false; }
    let [dx, dy, dz] = std::array::from_fn(|i| b.pos[i] - a.pos[i]);
    dx.hypot(dy).hypot(dz) > JUMP + 1.5 * a.speed.abs().max(b.speed.abs()) * (dt as f32 / 1000.)
}

const FRESH: Duration = Duration::from_secs(2);
const CONTIGUOUS: Duration = Duration::from_millis(250);
// If both speeds are below 0.5 m/s and acceleration is bounded by 2g,
// distance <= 0.5 T + 19.62 T^2 / 4 = 37.11 m at T=2.7 s.
// Ordinary driving heuristic, not an engine bound on impacts or warps.
const STANDING: Duration = Duration::from_millis(2700);

#[derive(Clone, Copy)]
pub(super) struct Watch<K> {
    key: K,
    last: Seen,
    received: Instant,
    pending: Option<(Seen, Instant)>,
}

impl<K> Watch<K> {
    pub fn waiting(&self) -> bool { self.pending.is_some() }
}

#[derive(Debug, PartialEq)]
pub(super) enum Step { Baseline, Idle, Attempt, Lost, Uncertain }

fn distance(a: Seen, b: Seen) -> f32 {
    let [x, y, z] = std::array::from_fn(|i| a.pos[i] - b.pos[i]);
    x.hypot(y).hypot(z)
}

pub(super) fn sample<K: Copy + Eq>(
    slot: &mut Option<Watch<K>>, key: K, last: Seen, received: Instant, now: Instant, driver_fresh: bool,
) -> Step {
    if driver_fresh { return observe(slot, key, last, received, now); }
    pause(slot, key, last, received, now)
}

// The 2 s freshness rule still gates every attempt. During a gap keep
// only a stationary origin that was already seen with fresh driver proof.
// A destination may arrive just before the matching driver refresh.
fn pause<K: Copy + Eq>(
    slot: &mut Option<Watch<K>>, key: K, last: Seen, received: Instant, now: Instant,
) -> Step {
    let Some(old) = slot.take() else { return Step::Idle };
    if old.waiting() { return Step::Lost; }
    if old.key == key && old.last.standing() && last.standing()
        && now.saturating_duration_since(old.received) <= STANDING
        && ((received == old.received && last == old.last)
            || (received > old.received && now.saturating_duration_since(received) < FRESH
                && jumped(old.last, last))) {
        *slot = Some(old);
    }
    Step::Idle
}

/// Attempt is provisional until the caller confirms departure. The first
/// correction anchors both the retry radius and deadline; neither slides.
fn observe<K: Copy + Eq>(
    slot: &mut Option<Watch<K>>, key: K, last: Seen, received: Instant, now: Instant,
) -> Step {
    if now.saturating_duration_since(received) >= FRESH {
        return pause(slot, key, last, received, now);
    }
    let old = slot.take();
    let lost = old.as_ref().is_some_and(Watch::waiting);
    let current = Watch { key, last, received, pending: None };
    *slot = Some(current);
    let Some(prev) = old.filter(|p| p.key == key) else {
        return if lost { Step::Lost } else { Step::Baseline };
    };
    let dt = last.time.wrapping_sub(prev.last.time);
    if let Some((target, since)) = prev.pending {
        if now.saturating_duration_since(since) >= FRESH || received < prev.received
            || dt >= 1 << 31 || (dt == 0 && last != prev.last)
            || distance(target, last) > 0.75 {
            return Step::Lost;
        }
        *slot = Some(Watch { pending: prev.pending, ..current });
        return Step::Attempt;
    }
    let limit = if prev.last.standing() && last.standing() { STANDING } else { CONTIGUOUS };
    // Bound sender time and actual receive interval independently. Do not
    // restart the retry clock when the driver report finally catches up.
    if dt > 0 && Duration::from_millis(u64::from(dt)) <= limit
        && received.checked_duration_since(prev.received).is_some_and(|d| !d.is_zero() && d <= limit)
        && now.saturating_duration_since(prev.received) <= STANDING
        && jumped(prev.last, last) {
        *slot = Some(Watch { pending: Some((last, received)), ..current });
        return Step::Attempt;
    }
    if last.speed.abs() < 0.3 && distance(prev.last, last) > 12.0 { Step::Uncertain } else { Step::Idle }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refused_edge_survives_only_on_same_fresh_destination() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut w = None;
        let a = seen(0., 0., 0., 1000);
        let b = seen(60., 0., 0., 1050);
        assert_eq!(observe(&mut w, 1, a, t, t), Step::Baseline);
        assert_eq!(observe(&mut w, 1, b, at(50), at(50)), Step::Attempt);
        let mut other = w;
        assert_eq!(observe(&mut other, 2, b, at(50), at(60)), Step::Lost);
        let mut moved = w;
        assert_eq!(observe(&mut moved, 1, seen(63., 0., 0., 1100), at(100), at(100)), Step::Lost);
        let mut stale = w;
        assert_eq!(observe(&mut stale, 1, b, at(50), at(2050)), Step::Lost);
        assert_eq!(observe(&mut w, 1, b, at(50), at(150)), Step::Attempt);
        let newer = seen(60., 0., 0., 2000);
        assert_eq!(observe(&mut w, 1, newer, at(1000), at(1000)), Step::Attempt);
        assert_eq!(observe(&mut w, 1, newer, at(1000), at(2050)), Step::Lost);
        assert_eq!(observe(&mut w, 1, newer, at(1000), at(2051)), Step::Idle);
    }

    #[test]
    fn gaps_and_lone_frames_do_not_start_follow() {
        let t = Instant::now();
        let later = t + Duration::from_secs(5);
        let mut w = None;
        let a = seen(0., 0., 0., 100);
        assert_eq!(observe(&mut w, 1, a, t, later), Step::Idle);
        assert_eq!(observe(&mut w, 1, a, later, later), Step::Baseline);
        let mut delayed = w;
        let late = later + Duration::from_secs(1);
        assert_eq!(observe(&mut delayed, 1, seen(80., 0., 0., 150), late, late), Step::Attempt);
        for (dt, distance) in [(5000, 80.), (50, 35.)] {
            let mut copy = w;
            let at = later + Duration::from_millis(dt);
            assert_eq!(observe(&mut copy, 1, seen(distance, 0., 0., 100 + dt as u32), at, at), Step::Uncertain);
        }
    }

    #[test]
    fn only_stationary_endpoints_bridge_a_short_gap() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        for ms in [300, 800, 1500, 2500] {
            for (start, end) in [(0.49, 0.49), (15., 15.), (22., 0.), (0., 0.5), (-0.5, 0.)] {
                let a = seen(0., 0., start, 100);
                let b = seen(60., 0., end, 100 + ms as u32);
                let mut w = None;
                assert_eq!(observe(&mut w, 1, a, t, t), Step::Baseline);
                // Simulate ticks during silence, not just the two packet arrivals.
                if ms >= 2000 {
                    assert_eq!(observe(&mut w, 1, a, t, at(2010)), Step::Idle);
                }
                let step = observe(&mut w, 1, b, at(ms), at(ms));
                assert_eq!(step == Step::Attempt, start.abs() < 0.5 && end.abs() < 0.5);
            }
        }
    }

    #[test]
    fn driver_silence_is_not_permission_or_a_new_baseline() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let a = seen(0., 0., 0., 100);
        let b = seen(60., 0., 0., 2600);
        let mut w = None;
        assert_eq!(sample(&mut w, 1, a, t, t, false), Step::Idle);
        assert!(w.is_none());
        assert_eq!(sample(&mut w, 1, a, t, t, true), Step::Baseline);
        assert_eq!(sample(&mut w, 1, a, t, at(2100), false), Step::Idle);
        let mut changed = w;
        assert_eq!(sample(&mut changed, 2, a, t, at(2200), false), Step::Idle);
        assert!(changed.is_none());
        assert_eq!(sample(&mut w, 1, b, at(2500), at(2500), false), Step::Idle);
        assert_eq!(sample(&mut w, 1, b, at(2500), at(2520), true), Step::Attempt);
        let mut stale = w;
        assert_eq!(sample(&mut stale, 1, b, at(2500), at(2530), false), Step::Lost);
        assert_eq!(sample(&mut w, 1, b, at(2500), at(4499), true), Step::Attempt);
        assert_eq!(sample(&mut w, 1, b, at(2500), at(4500), true), Step::Lost);
    }

    #[test]
    fn sender_and_receipt_limits_are_independent() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        for (sent, rx) in [(3000, 100), (100, 3000), (0, 500), (500, 0), (5000, 5000)] {
            let mut w = None;
            observe(&mut w, 1, seen(0., 0., 0., 10), t, t);
            assert_ne!(observe(&mut w, 1, seen(80., 0., 0., 10 + sent), at(rx), at(rx)), Step::Attempt);
        }
        let mut w = None;
        observe(&mut w, 1, seen(0., 0., 0., 10), t, t);
        assert_ne!(observe(&mut w, 1, seen(80., 0., 0., 810), at(800), at(2800)), Step::Attempt);
        let mut s = PlayerState::default();
        s.velocity[1] = 30.;
        assert!(!Seen::new(&s).unwrap().standing());
    }

    fn seen(x: f32, z: f32, speed: f32, time: u32) -> Seen {
        Seen { pos: [x, 0., z], speed, slow_velocity: true, time }
    }

    #[test]
    fn driving_and_gaps_use_the_whole_clock_interval() {
        let a = seen(0., 0., 60., 1000);
        assert!(!jumped(a, seen(3., 0., 60., 1050)));
        assert!(!jumped(a, seen(60., 0., 60., 2000)));
        assert!(!jumped(a, seen(120., 2., 0., 3000)));
        assert!(!jumped(a, seen(240., 0., 60., 5000)));
        assert!(!jumped(seen(0., 0., 100., 1000), seen(400., 0., 100., 5000)));
        assert!(!jumped(a, seen(1000., 0., 0., 900)));
        assert!(!jumped(a, seen(1000., 0., 0., 1000)));
        assert!(!jumped(seen(0., 0., 0., 1000), seen(30., 0., 0., 1050)));
        assert!(jumped(a, seen(100., 0., 0., 1050)));
    }

    #[test]
    fn a_single_ground_correction_even_between_different_elevations() {
        for z in [-350., 350.] {
            assert!(jumped(seen(0., 0., 0., 1000), seen(4000., z, 0., 17000)));
        }
    }

    #[test]
    fn unreadable_places_are_not_followed() {
        let mut s = PlayerState::default();
        assert!(Seen::new(&s).is_some());
        s.pos[1] = f32::NAN;
        assert!(Seen::new(&s).is_none());
        s.pos[1] = 5.;
        s.speed = f32::INFINITY;
        assert!(Seen::new(&s).is_none());
    }
}
