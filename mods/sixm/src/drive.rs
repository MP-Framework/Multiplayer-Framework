//! The driver's own inputs, so a copy of their car turns its wheels as they
//! do (even standing still) instead of as guessed from its path.
//!
//! They ride in the second number of a driven car's [`PlayerState::aim`],
//! beside its damage (`crate::damage` has the other two): a whole number,
//! bit 0 set when sent, bits 1-8 the steering, bit 9 the handbrake. Games
//! without it leave zero there.
//!
//! Not sent: throttle and brake (nothing found yet that shows them on a
//! copy whose speed we set).

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use larp_mod_api::{Args, Guid, Mod, natives as n, pad, vk};
use larp_net::{PlayerState, flags};

const SENT: u32 = 1;
const HANDBRAKE: u32 = 1 << 9;
/// The front wheels' most (radians) standing still.
const LOCK: f32 = 0.6;
/// A stick this near the middle is let go.
const DEAD: f32 = 0.12;

fn pack(steer: f32, handbrake: bool) -> f32 {
    let steer = (steer.clamp(-1.0, 1.0) * 127.0).round() as i32 + 128;
    (SENT | (steer as u32) << 1 | if handbrake { HANDBRAKE } else { 0 }) as f32
}

/// (steering, -1 left to 1 right, handbrake) from a state that has them.
pub fn unpack(s: &PlayerState) -> Option<(f32, bool)> {
    let v = s.aim[1];
    let aiming = s.flags & (flags::AIMING | flags::SHOOTING) != 0;
    if aiming || v.fract() != 0.0 || !(1.0..1024.0).contains(&v) || v as u32 & SENT == 0 {
        return None;
    }
    let v = v as u32;
    let steer = ((v >> 1 & 0xFF) as i32 - 128) as f32 / 127.0;
    Some((steer.clamp(-1.0, 1.0), v & HANDBRAKE != 0))
}

/// What we are pressing, for our car's state while we drive it.
pub fn read(m: &Mod) -> f32 {
    let stick = m.pad().map_or(0.0, |p| p.left_x);
    let keys = f32::from(u8::from(m.key_down(vk::key('D')))) - f32::from(u8::from(m.key_down(vk::key('A'))));
    let steer = if keys != 0.0 { keys } else if stick.abs() > DEAD { stick } else { 0.0 };
    pack(steer, m.key_down(vk::SPACE) || m.pad_down(pad::RIGHT_SHOULDER))
}

/// The front wheels' angle (radians, left positive) for `steer` at `speed`:
/// the game turns them less the faster the car goes.
pub fn angle(steer: f32, speed: f32) -> f32 {
    -steer * LOCK / (1.0 + speed.abs() / 20.0)
}

/// Copies with their handbrake on.
static HELD: Mutex<Option<HashSet<Guid>>> = Mutex::new(None);

pub fn handbrake(m: &Mod, car: Guid, on: bool) {
    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    let held = held.get_or_insert_with(HashSet::new);
    if if on { held.insert(car) } else { held.remove(&car) } {
        m.call(n::SET_VEHICLE_HANDBRAKE, &Args::new().guid(car).bool(on));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_ride_in_a_cars_state() {
        for (steer, hand) in [(0.0, false), (1.0, true), (-1.0, false)] {
            let s = PlayerState { aim: [1.0, pack(steer, hand), 65536.0], ..PlayerState::default() };
            assert_eq!(unpack(&s), Some((steer, hand)));
        }
        // A game that sends none, or a place aimed at.
        assert_eq!(unpack(&PlayerState::default()), None);
        let s = PlayerState { aim: [1.0, pack(0.5, false), 3.0], flags: flags::AIMING, ..PlayerState::default() };
        assert_eq!(unpack(&s), None);
    }
}
