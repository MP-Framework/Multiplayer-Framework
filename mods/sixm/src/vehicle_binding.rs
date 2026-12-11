//! Local, pure rules for choosing whether a vehicle request may be bound.
//! A model is not an object ID. Never select one of two matching new vehicles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice<T> {
    Wait,
    Unique(T),
    Ambiguous,
}
pub(super) fn unique<T>(mut fresh: impl Iterator<Item = T>) -> Choice<T> {
    match (fresh.next(), fresh.next()) {
        (None, _) => Choice::Wait,
        (Some(g), None) => Choice::Unique(g),
        _ => Choice::Ambiguous,
    }
}
/// Even different models can physically spawn inside each other. The
/// larger same-model exclusion also protects async handle attribution.
pub(super) fn overlaps(same_model: bool, distance: f32, radius: f32) -> bool {
    if (0.0..3.0).contains(&distance) { return true; }
    same_model && distance.is_finite() && distance < radius * 2.0
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MissingHost {
    Wait,
    DriverCopy,
}
pub(super) fn without_host(seat: i8, driver_flag: bool) -> MissingHost {
    if seat == -1 && driver_flag {
        MissingHost::DriverCopy
    } else {
        MissingHost::Wait
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_nearest_or_first_wins() {
        assert_eq!(unique([].into_iter()), Choice::<u64>::Wait);
        assert_eq!(unique([4].into_iter()), Choice::Unique(4));
        for a in [[3, 4], [4, 3]] {
            assert_eq!(unique(a.into_iter()), Choice::Ambiguous)
        }
    }
    #[test]
    fn intersecting_search_disks() {
        assert!(overlaps(true, 12., 8.));
        assert!(overlaps(false, 1., 8.));
        assert!(!overlaps(false, 3.1, 8.));
        assert!(!overlaps(true, 16., 8.))
    }
    #[test]
    fn only_confirmed_driver_makes_private_copy() {
        assert_eq!(without_host(0, false), MissingHost::Wait);
        assert_eq!(without_host(0, true), MissingHost::Wait);
        assert_eq!(without_host(-1, false), MissingHost::Wait);
        assert_eq!(without_host(-1, true), MissingHost::DriverCopy);
    }
}

use std::time::{Duration, Instant};
pub(super) const PROBE_GAP: Duration = Duration::from_millis(40);
const PER_OBJECT_GAP: Duration = Duration::from_millis(200);
#[derive(Clone, Copy, Debug)]
pub(super) struct ProbeState {
    pub seen: Option<Instant>,
    pub last: Option<Instant>,
    pub started: Instant,
}
impl ProbeState {
    pub fn new(t: Instant) -> Self {
        Self {
            seen: None,
            last: None,
            started: t,
        }
    }
}
/// Least recently checked eligible request first; stale/non-rendered waiters cannot hold the queue.
pub(super) fn probe_turn<'a>(
    rows: impl Iterator<Item = (usize, &'a ProbeState)>,
    now: Instant,
    last: Option<Instant>,
) -> Option<usize> {
    if last.is_some_and(|t| now.saturating_duration_since(t) < PROBE_GAP) {
        return None;
    }
    rows.filter(|(_, r)| {
        r.seen
            .is_some_and(|t| now.saturating_duration_since(t) <= Duration::from_millis(250))
            && r.last
                .is_none_or(|t| now.saturating_duration_since(t) >= PER_OBJECT_GAP)
    })
    .min_by_key(|(_, r)| r.last.unwrap_or(r.started))
    .map(|(i, _)| i)
}
#[cfg(test)]
mod budget_tests {
    use super::*;
    #[test]
    fn crowded_boundary_has_bounded_fair_probe_cost() {
        let t = Instant::now();
        let mut rows = [ProbeState::new(t); 10];
        let mut count = [0; 10];
        let mut last = None;
        let mut scanned = 0;
        for ms in 0..=1000 {
            let now = t + Duration::from_millis(ms);
            for i in 0..rows.len() {
                rows[i].seen = Some(now);
                if probe_turn(rows.iter().enumerate(), now, last) == Some(i) {
                    if let Some(prev) = rows[i].last {
                        assert!(now.duration_since(prev) >= PER_OBJECT_GAP)
                    }
                    rows[i].last = Some(now);
                    last = Some(now);
                    count[i] += 1;
                    scanned += 1;
                }
            }
        }
        assert!(scanned <= 26);
        assert!(count.iter().all(|&n| n >= 2));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Admission {
    Issue,
    Resume,
    Hold,
    Wait,
}
pub(super) fn admission(tracked: Option<bool>, overlaps: bool, full: bool) -> Admission {
    match tracked {
        Some(true) => Admission::Resume,
        Some(false) => Admission::Hold,
        None if overlaps || full => Admission::Wait,
        None => Admission::Issue,
    }
}
/// Unreadable evidence cannot convert a possible second candidate into a positive identification.
pub(super) fn resolve<T>(evidence: impl Iterator<Item = Result<Option<T>, ()>>) -> Choice<T> {
    let mut found = None;
    let mut unknown = false;
    for item in evidence {
        match item {
            Ok(Some(g)) if found.is_none() => found = Some(g),
            Ok(Some(_)) => return Choice::Ambiguous,
            Ok(None) => {}
            Err(()) => unknown = true,
        }
    }
    if unknown {
        Choice::Wait
    } else {
        found.map_or(Choice::Wait, Choice::Unique)
    }
}
pub(super) fn candidate<T>(
    g: T,
    expected: u64,
    live: Option<u64>,
    distance: Option<f32>,
    radius: f32,
) -> Result<Option<T>, ()> {
    if live.is_some_and(|m| m != expected) || distance.is_some_and(|d| d.is_finite() && d >= radius)
    {
        return Ok(None);
    }
    match (live, distance) {
        (Some(_), Some(d)) if d.is_finite() && d >= 0. => Ok(Some(g)),
        _ => Err(()),
    }
}
#[cfg(test)]
mod evidence_tests {
    use super::*;
    #[test]
    fn unknown_is_not_a_unique_candidate() {
        let a = candidate(11, 7, Some(7), Some(2.), 8.);
        let missing = candidate(12, 7, None, Some(1.), 8.);
        assert_eq!(resolve([a, missing].into_iter()), Choice::Wait);
        assert_eq!(
            resolve([a, candidate(12, 7, Some(8), None, 8.)].into_iter()),
            Choice::Unique(11)
        );
        assert_eq!(
            resolve([a, candidate(13, 7, Some(7), Some(1.), 8.)].into_iter()),
            Choice::Ambiguous
        );
        assert_eq!(candidate(1, 7, Some(7), Some(f32::NAN), 8.), Err(()));
    }
    #[test]
    fn unresolved_requests_never_fall_back_to_another_submission() {
        assert_eq!(admission(Some(false), false, false), Admission::Hold);
        assert_eq!(admission(Some(true), true, true), Admission::Resume);
        assert_eq!(admission(None, true, false), Admission::Wait);
        assert_eq!(admission(None, false, true), Admission::Wait);
        assert_eq!(admission(None, false, false), Admission::Issue);
    }
}
