//! Diagnostics for moving, unoccupied cars. Never claim or dispose of an ambient entity.
//!
//! A seat can be empty while the game still has work referring to its car.
//! Neither an occupancy snapshot nor a delay gives us ownership of that lifetime.
//! The population system continues to manage the car; this observer only reports it.
//!
//! Timing from SixMP research notes (sixmp.online, "driverless cars", CC BY 4.0;
//! title 1.0.2.1). No code from there.
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use larp_mod_api::Guid;

/// Within this of the player (m).
pub(crate) const NEAR: f32 = 80.0;
/// For this long, empty and moving.
pub(crate) const FOR: Duration = Duration::from_secs(6);
/// Faster than this is moving (m/s): a parked car nudged in a crash isn't.
pub(crate) const MOVING: f32 = 2.0;

/// Looks further apart than this (a pause, a load, ghosts off) start every
/// car again: one look after a gap says nothing about the time between.
pub(crate) const GAP: Duration = Duration::from_secs(2);

/// At most one new observation per look. This limits log traffic, not entity work.
const REPORTS_PER_LOOK: usize = 1;

/// A speed read (m/s) that counts as moving; NaN never does.
pub(crate) fn moving(speed: f32) -> bool {
    speed.is_finite() && speed > MOVING
}

/// What the game said about one car near us; `None` where a read failed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Reads {
    pub mission: Option<bool>,
    /// m/s.
    pub speed: Option<f32>,
    /// Each seat, the driver's first: empty or not. `None` for all of them
    /// when the seat count couldn't be read.
    pub seats: Option<Vec<Option<bool>>>,
    /// The driver's seat read as free.
    pub driver_free: Option<bool>,
}

/// A car that counts as empty and moving: only on reads that all answered,
/// confirming it isn't a mission car, moves, and has nobody in any seat (the
/// driver's read both ways).
pub(crate) fn eligible(r: &Reads) -> bool {
    r.mission == Some(false)
        && r.speed.is_some_and(moving)
        && r.seats.as_ref().is_some_and(|seats| !seats.is_empty() && seats.iter().all(|&empty| empty == Some(true)))
        && r.driver_free == Some(true)
}

/// Cars read as empty and moving, and which have already been reported this visit.
#[derive(Default)]
pub(crate) struct Watch {
    since: HashMap<Guid, Instant>,
    reported: HashSet<Guid>,
    last: Option<Instant>,
}

impl Watch {
    /// Return recently qualified handles for diagnostics. A result is not authority
    /// to claim, move, hide, release or delete a vehicle.
    pub(crate) fn observe(&mut self, candidates: impl IntoIterator<Item = Guid>, now: Instant) -> Vec<Guid> {
        let seen: HashSet<Guid> = candidates.into_iter().collect();
        if self.last.is_none_or(|last| now.saturating_duration_since(last) > GAP) {
            self.since.clear();
            self.reported.clear();
        }
        self.last = Some(now);
        self.since.retain(|g, _| seen.contains(g));
        self.reported.retain(|g| seen.contains(g));
        let mut due = Vec::new();
        for g in seen {
            let since = *self.since.entry(g).or_insert(now);
            if !self.reported.contains(&g) && now.saturating_duration_since(since) >= FOR {
                due.push((since, g));
            }
        }
        due.sort_unstable_by_key(|&(since, g)| (since, g.high, g.low));
        due.into_iter().take(REPORTS_PER_LOOK).map(|(_,g)| {
            self.reported.insert(g);
            g
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn g(n: u64) -> Guid { Guid { low: n, high: 1 } }

    fn looks(w: &mut Watch, t: Instant, from: u64, to: u64, cars: &[Guid]) -> Vec<Guid> {
        (from..=to).flat_map(|s| w.observe(cars.iter().copied(), t + Duration::from_secs(s))).collect()
    }

    #[test]
    fn only_six_seconds_in_a_row_make_a_ghost() {
        let mut w = Watch::default();
        let t = Instant::now();
        assert!(looks(&mut w, t, 0, 3, &[g(1), g(2)]).is_empty());
        // 2 stops (or gets a driver): it starts again when it moves empty again (at 5).
        assert!(looks(&mut w, t, 4, 4, &[g(1)]).is_empty());
        assert!(looks(&mut w, t, 5, 5, &[g(1), g(2)]).is_empty());
        assert_eq!(looks(&mut w, t, 6, 6, &[g(1), g(2)]), vec![g(1)]);
        // Taken away once, not again; 2 at 5 + 6.
        assert!(looks(&mut w, t, 7, 10, &[g(2)]).is_empty());
        assert_eq!(looks(&mut w, t, 11, 11, &[g(2)]), vec![g(2)]);
    }

    #[test]
    fn a_gap_between_looks_starts_every_car_again() {
        let mut w = Watch::default();
        let t = Instant::now();
        assert!(looks(&mut w, t, 0, 3, &[g(1)]).is_empty());
        // Nothing looked for 10 s (paused, or ghosts off): one look isn't 6 s.
        assert!(looks(&mut w, t, 13, 18, &[g(1)]).is_empty());
        assert_eq!(looks(&mut w, t, 19, 19, &[g(1)]), vec![g(1)]);
    }

    fn empty() -> Reads {
        Reads { mission: Some(false), speed: Some(8.0), seats: Some(vec![Some(true); 4]), driver_free: Some(true) }
    }

    #[test]
    fn only_a_fully_read_empty_moving_car_is_eligible() {
        assert!(eligible(&empty()));
        let not = |change: fn(&mut Reads)| { let mut r = empty(); change(&mut r); !eligible(&r) };
        assert!(not(|r| r.mission = None));
        assert!(not(|r| r.mission = Some(true)));
        assert!(not(|r| r.speed = None));
        assert!(not(|r| r.speed = Some(f32::NAN)));
        assert!(not(|r| r.speed = Some(1.0)));
        assert!(not(|r| r.seats = None));
        assert!(not(|r| r.seats = Some(vec![])));
        assert!(not(|r| r.seats = Some(vec![Some(true), None, Some(true)])));
        assert!(not(|r| r.seats = Some(vec![Some(false), Some(true)])));
        assert!(not(|r| r.seats = Some(vec![Some(true), Some(false)])));
        assert!(not(|r| r.driver_free = None));
        assert!(not(|r| r.driver_free = Some(false)));
    }

    #[test]
    fn a_rejected_look_breaks_the_streak() {
        let mut w = Watch::default();
        let t = Instant::now();
        assert!(looks(&mut w, t, 0, 4, &[g(1)]).is_empty());
        // At 5 a read failed (or someone got in): not in the look.
        assert!(looks(&mut w, t, 5, 5, &[]).is_empty());
        // 6 s from the start, but the streak began again at 6.
        assert!(looks(&mut w, t, 6, 11, &[g(1)]).is_empty());
        assert_eq!(looks(&mut w, t, 12, 12, &[g(1)]), vec![g(1)]);
    }

    #[test]
    fn a_failed_speed_read_is_not_moving() {
        assert!(!moving(f32::NAN) && !moving(f32::INFINITY) && !moving(MOVING) && moving(MOVING + 0.1));
    }

    #[test]
    fn a_report_is_bounded_and_never_repeated_while_the_car_stays() {
        let mut w = Watch::default();
        let t = Instant::now();
        let both = [g(2), g(1), g(1)];
        assert!(looks(&mut w, t, 0, 5, &both).is_empty());
        assert_eq!(w.observe(both, t + Duration::from_secs(6)), [g(1)]);
        assert_eq!(w.observe(both, t + Duration::from_secs(7)), [g(2)]);
        assert!(looks(&mut w, t, 8, 18, &both).is_empty());
        assert!(looks(&mut w, t, 19, 19, &[g(2)]).is_empty());
        assert_eq!(looks(&mut w, t, 20, 26, &both), [g(1)]);
    }
}
