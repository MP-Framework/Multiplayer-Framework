//! Typed calls of the natives in [`crate::natives`]: each returns `None`
//! when the native could not be called (outside a tick, or not in this
//! build).

use crate::natives as n;
use crate::{Args, Guid, Mod, Vector3};

/// The player's ped, if there is one yet.
pub fn player_ped(m: &Mod) -> Option<Guid> {
    m.call(n::PLAYER_PED_ID, &Args::new()).map(|r| r.guid()).filter(|g| g.is_some())
}

pub fn coords(m: &Mod, entity: Guid) -> Option<Vector3> {
    m.call(n::GET_ENTITY_COORDS, &Args::new().guid(entity).bool(true)).map(|r| r.vector())
}

pub fn heading(m: &Mod, entity: Guid) -> Option<f32> {
    m.call(n::GET_ENTITY_HEADING, &Args::new().guid(entity)).map(|r| r.float())
}

pub fn health(m: &Mod, entity: Guid) -> Option<i32> {
    m.call(n::GET_ENTITY_HEALTH, &Args::new().guid(entity)).map(|r| r.int())
}

pub fn set_invincible(m: &Mod, entity: Guid, on: bool) -> Option<()> {
    m.call(n::SET_ENTITY_INVINCIBLE, &Args::new().guid(entity).bool(on)).map(|_| ())
}

/// Moves `entity` to `to` (no axis kept, no area cleared).
pub fn teleport(m: &Mod, entity: Guid, to: Vector3) -> Option<()> {
    let args = Args::new().guid(entity).vector(to).bool(false).bool(false).int(0).int(0).float(0.0);
    m.call(n::SET_ENTITY_COORDS, &args).map(|_| ())
}

pub fn in_any_vehicle(m: &Mod, ped: Guid) -> Option<bool> {
    m.call(n::IS_PED_IN_ANY_VEHICLE, &Args::new().guid(ped).bool(false).bool(false).bool(false)).map(|r| r.bool())
}

/// The time of day: hours and minutes.
pub fn clock(m: &Mod) -> Option<(i32, i32)> {
    let h = m.call(n::GET_CLOCK_HOURS, &Args::new())?.int();
    let min = m.call(n::GET_CLOCK_MINUTES, &Args::new())?.int();
    Some((h, min))
}

pub fn set_clock(m: &Mod, hour: i32, minute: i32) -> Option<()> {
    m.call(n::SET_CLOCK_TIME, &Args::new().int(hour).int(minute).int(0).bool(false)).map(|_| ())
}

/// Milliseconds of game time.
pub fn game_timer(m: &Mod) -> Option<i32> {
    m.call(n::GET_GAME_TIMER, &Args::new()).map(|r| r.int())
}
