//! The ride key (H, or pad RB + d-pad right): into a passenger seat of the
//! nearest car that is another player's here.

use larp_mod_api::{Guid, Mod, game, pad};

use crate::{keys, net, objects, puppets, world};

/// How near the car has to be (m).
const REACH: f32 = 6.0;

pub fn tick(m: &Mod) {
    let chord = m.pad_down(pad::RIGHT_SHOULDER) && m.pad_pressed(pad::RIGHT);
    if (m.key_pressed(keys::of(m, keys::Action::Ride)) || chord) && !crate::resources::holding_input() {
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
    (0..world::passenger_seats(m, car)).find(|&s| world::ped_in_seat(m, car, s).is_none())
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
