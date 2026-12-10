//! The ride key (H, or pad RB + d-pad right): into a passenger seat of the
//! nearest car that is another player's here.

use larp_mod_api::{Guid, Mod, game};

use crate::{keys, net, objects, puppets, world};

/// How near the car has to be (m).
const REACH: f32 = 6.0;

pub fn tick(m: &Mod) {
    if keys::pressed(m,keys::Action::Ride) && !crate::resources::holding_input() {
        match get_in(m) {
            Ok(done) => m.notify(&done, 2000),
            Err(e) => m.notify(&e, 3000),
        }
    }
}

/// The nearest car of another player within `reach` of `me`.
fn beside(m: &Mod, me: Guid, reach: f32) -> Option<Guid> {
    let view = net::view()?;
    let here = game::coords(m, me)?;
    let mut cars = puppets::vehicles();
    cars.extend(objects::vehicles(&view).into_iter().filter(|c| Some(c.0) != view.id).map(|c| c.1));
    cars.into_iter()
        .filter_map(|g| game::coords(m, g).map(|c| (c.distance(here), g)))
        .filter(|(d, _)| *d <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, g)| g)
}

fn free_seat(m: &Mod, car: Guid) -> Option<i32> {
    (0..world::passenger_seats(m, car)).find(|&s| world::seat_occupant(m, car, s) == Some(None))
}

// Bridge a brief passenger seat-query gap (five 20 Hz snapshots), never a
// vehicle change or a driver guess. Do not refresh the deadline on a miss.
#[derive(Default)]
pub(super) struct SeatMemory(Option<(Guid, Guid, i8, std::time::Instant)>);
impl SeatMemory {
    pub(super) fn sample(&mut self, ped: Guid, car: Guid, observed: Option<i8>, now: std::time::Instant) -> Option<i8> {
        if let Some(seat) = observed {
            self.0 = (seat >= 0).then_some((ped, car, seat, now));
            return Some(seat);
        }
        if let Some((p, c, seat, at)) = self.0 {
            if p == ped && c == car && now.saturating_duration_since(at) <= std::time::Duration::from_millis(250) {
                return Some(seat);
            }
        }
        self.0 = None;
        None
    }
}
pub(super) fn may_board<T>(observed: Option<Option<T>>) -> bool {
    matches!(observed, Some(None))
}

#[cfg(test)]
mod tests {
    use super::{Guid, SeatMemory, may_board};
    #[test]
    fn passenger_grace_never_leaks_to_a_driver_another_car_or_a_later_trip() {
        use std::time::{Duration, Instant};
        let now = Instant::now();
        let p = Guid {low: 1, high: 0};
        let c = Guid {low: 2, high: 0};
        let other = Guid {low: 3, high: 0};
        let mut m = SeatMemory::default();
        assert_eq!(m.sample(p,c,None,now),None);
        assert_eq!(m.sample(p,c,Some(1),now),Some(1));
        assert_eq!(m.sample(p,c,None,now+Duration::from_millis(249)),Some(1));
        assert_eq!(m.sample(p,c,None,now+Duration::from_millis(251)),None);
        m.sample(p,c,Some(2),now);
        assert_eq!(m.sample(p,other,None,now),None);
        assert_eq!(m.sample(p,c,None,now),None);
        assert_eq!(m.sample(p,c,Some(-1),now),Some(-1));
        assert_eq!(m.sample(p,c,None,now),None);
    }
    #[test]
    fn remote_seat_assignment_never_displaces_an_occupant() {
        assert!(!may_board(Some(Some(42))));
        assert!(!may_board::<i32>(None));
        assert!(may_board::<i32>(Some(None)));
    }
}

/// `ride`.
pub fn get_in(m: &Mod) -> Result<String, String> {
    net::view().ok_or("not connected")?;
    let me = game::player_ped(m).ok_or("no player")?;
    if world::vehicle_of(m, me).is_some() {
        return Err("you are in a car already".into());
    }
    let car = beside(m, me, REACH).ok_or("no other player's car beside you")?;
    let seat = free_seat(m, car).ok_or("no free seat")?;
    world::board(m, me, car, seat);
    Ok("riding along".into())
}
