//! A shared car changes place once, on the ground. Never infer altitude stages
//! from a height difference: the two roads may be at very different heights.
use std::time::Duration;

use larp_net::PlayerState;

const JUMP: f32 = 40.0;
pub(super) const LIMIT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Seen {
    pub pos: [f32; 3],
    speed: f32,
    time: u32,
}

impl Seen {
    pub fn new(s: &PlayerState) -> Option<Self> {
        (s.pos.iter().all(|v| v.is_finite() && v.abs() < 100_000.0) && s.speed.is_finite())
            .then_some(Self { pos: s.pos, speed: s.speed, time: s.time })
    }
}

/// Allow the full interval, not just the first two seconds of a packet gap.
/// A clock reset or repeated frame is not evidence of a teleport.
pub(super) fn jumped(a: Seen, b: Seen) -> bool {
    let dt = b.time.wrapping_sub(a.time);
    if dt == 0 || dt >= 1 << 31 { return false; }
    let [dx, dy, dz] = std::array::from_fn(|i| b.pos[i] - a.pos[i]);
    dx.hypot(dy).hypot(dz) > JUMP + 1.5 * a.speed.abs().max(b.speed.abs()) * (dt as f32 / 1000.)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(x: f32, z: f32, speed: f32, time: u32) -> Seen {
        Seen { pos: [x, 0., z], speed, time }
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
