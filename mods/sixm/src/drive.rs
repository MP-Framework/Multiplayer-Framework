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

use std::collections::HashMap;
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
    // Host pad/key snapshots retain physical keys during UI capture so the menus
    // can use them; those inputs are not delivered to the driving game.
    if !crate::controller::foreground() || crate::resources::holding_input() || crate::console::is_open()
        || crate::menu::is_open() || crate::nui::captures_game_input() { return 0.0; }
    let frame=m.pad();
    let stick = frame.map_or(0.0, |p| p.left_x);
    let keys = f32::from(u8::from(m.key_down(vk::key('D')))) - f32::from(u8::from(m.key_down(vk::key('A'))));
    let steer = if keys != 0.0 { keys } else if stick.abs() > DEAD { stick } else { 0.0 };
    pack(steer, m.key_down(vk::SPACE) || frame.is_some_and(|p|p.buttons & pad::RIGHT_SHOULDER != 0))
}

/// The front wheels' angle (radians, left positive) for `steer` at `speed`:
/// the game turns them less the faster the car goes.
pub fn angle(steer: f32, speed: f32) -> f32 {
    -steer * LOCK / (1.0 + speed.abs() / 20.0)
}

/// Last *successfully dispatched* command per replica. None input can only undo
/// a SixM-applied hold: it is not a new drive command and must not affect an unknown car.
static BRAKES: Mutex<Option<HashMap<Guid,bool>>> = Mutex::new(None);

fn brake_change(last:Option<bool>, desired:Option<bool>) -> Option<bool> {
    match desired {
        Some(next) if last!=Some(next)=>Some(next),
        None if last==Some(true)=>Some(false),
        _=>None
    }
}
fn sync_brake(last:&mut HashMap<Guid,bool>, car:Guid, desired:Option<bool>, write:impl FnOnce(bool)->bool) {
    if let Some(next)=brake_change(last.get(&car).copied(),desired) {
        if write(next) {last.insert(car,next);}
    }
}
pub fn apply_brake(m:&Mod, car:Guid, requested:Option<bool>) {
    let mut guard=BRAKES.lock().unwrap_or_else(PoisonError::into_inner);
    sync_brake(guard.get_or_insert_with(HashMap::new),car,requested,|on|
        m.call(n::SET_VEHICLE_HANDBRAKE,&Args::new().guid(car).bool(on)).is_some());
}
/// No engine write on transfer to the local driver or retirement.
pub fn forget_brake(car:Guid) {
    if let Some(b)=BRAKES.lock().unwrap_or_else(PoisonError::into_inner).as_mut(){b.remove(&car);}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_is_not_a_command_and_failed_edges_retry() {
        let car=Guid{low:2,high:5};let mut cache=HashMap::new();
        sync_brake(&mut cache,car,None,|_|panic!("unknown must not affect untracked cars"));
        sync_brake(&mut cache,car,Some(false),|on|{assert!(!on);true});
        sync_brake(&mut cache,car,Some(false),|_|panic!("duplicate successful off"));
        sync_brake(&mut cache,car,Some(true),|on|{assert!(on);false});
        assert_eq!(cache.get(&car),Some(&false));
        sync_brake(&mut cache,car,Some(true),|on|{assert!(on);true});
        sync_brake(&mut cache,car,None,|on|{assert!(!on);false});
        assert_eq!(cache.get(&car),Some(&true));
        sync_brake(&mut cache,car,None,|on|{assert!(!on);true});
        sync_brake(&mut cache,car,None,|_|panic!("unknown must not keep overriding local controls"));
    }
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
