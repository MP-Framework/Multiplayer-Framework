//! Ghost cars: the game's traffic that moves with nobody in it.
//!
//! Far from the player most of the game's moving traffic is empty: it gets
//! drivers as it comes within about 70-100 m. A car that is still empty and
//! moving within [`NEAR`] for [`FOR`] never got one, and shows as a car
//! driving itself. It is taken away in the game that has it. It is never
//! shared either: only traffic with a driver is (see `npcs`).
//!
//! Ideas and numbers from SixMP's research notes (sixmp.online, "driverless
//! cars", CC BY 4.0, title 1.0.2.1); no code from there.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use larp_mod_api::Guid;

/// Within this of the player (m).
pub(crate) const NEAR: f32 = 80.0;
/// For this long, empty and moving.
pub(crate) const FOR: Duration = Duration::from_secs(6);
/// Faster than this is moving (m/s): a parked car nudged in a crash isn't.
pub(crate) const MOVING: f32 = 2.0;

/// Since when each car near us has been empty and moving.
#[derive(Default)]
pub(crate) struct Watch {
    since: HashMap<Guid, Instant>,
}

impl Watch {
    /// One look at the cars near the player: those empty and moving, and
    /// nothing else. Returns the ones that have been so for [`FOR`]; a car
    /// that stopped, got someone in or left the area starts again.
    pub(crate) fn look(&mut self, empty_moving: impl IntoIterator<Item = Guid>, now: Instant) -> Vec<Guid> {
        let seen: Vec<Guid> = empty_moving.into_iter().collect();
        self.since.retain(|g, _| seen.contains(g));
        let mut ghosts = Vec::new();
        for g in seen {
            let since = *self.since.entry(g).or_insert(now);
            if now.saturating_duration_since(since) >= FOR {
                ghosts.push(g);
            }
        }
        for g in &ghosts {
            self.since.remove(g);
        }
        ghosts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn g(n: u64) -> Guid { Guid { low: n, high: 1 } }

    #[test]
    fn only_six_seconds_in_a_row_make_a_ghost() {
        let mut w = Watch::default();
        let t = Instant::now();
        assert!(w.look([g(1), g(2)], t).is_empty());
        assert!(w.look([g(1), g(2)], t + Duration::from_secs(3)).is_empty());
        // 2 stops (or gets a driver): it starts again when it moves empty again (at FOR).
        assert!(w.look([g(1)], t + Duration::from_secs(4)).is_empty());
        assert_eq!(w.look([g(1), g(2)], t + FOR), vec![g(1)]);
        // Taken away once, not again.
        assert!(w.look([g(2)], t + FOR + Duration::from_secs(1)).is_empty());
        assert_eq!(w.look([g(2)], t + FOR + FOR), vec![g(2)]);
    }
}
