//! Car damage, the same in every game: body health, broken windows and
//! doors, and the owner's wreck state.
//!
//! Whoever sends a car's state (its driver, or the owner of a shared car)
//! puts the damage in [`PlayerState::aim`], which a car's state has no other
//! use for; every copy is brought to it. What our player does to a copy goes
//! to its owner as an impact.
//!
//! Not sent: dents (no way to read them), tyres, and engine health (what the
//! game reads back does not follow from what is set; checked live).

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use larp_mod_api::{Args, Guid, Mod, game, natives as n};
use larp_net::{PlayerState, flags};

use crate::world;

const WINDOWS: u8 = 8;
/// In [`Damage::parts`]: windows from bit 0, broken doors from bit 8.
const DOORS_AT: u32 = 8;
const EXPLODED: u32 = 1 << 14;
/// Always set, so a state with no damage in it is told from an undamaged car.
const SENT: u32 = 1 << 16;
/// Parts are asked for this often (a call each); health every send.
const PARTS_EVERY: Duration = Duration::from_millis(500);
/// Body health (0 to 1) a copy must lose to our player for it to count.
const HURT: f32 = 0.01;
/// Impacts carry whole numbers: body health in thousandths.
const WHOLE: f32 = 1000.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Damage {
    /// As the game reads it, 0 to 1.
    body: f32,
    parts: u32,
}

impl Damage {
    fn pack(self) -> [f32; 3] {
        [self.body, 0.0, (self.parts | SENT) as f32]
    }

    fn unpack(s: &PlayerState) -> Option<Damage> {
        let [body, _, parts] = s.aim;
        let aiming = s.flags & (flags::AIMING | flags::SHOOTING) != 0;
        let whole = parts.fract() == 0.0 && (SENT as f32..(2 * SENT) as f32).contains(&parts);
        (!aiming && whole && (0.0..=1.0).contains(&body)).then(|| Damage { body, parts: parts as u32 & !SENT })
    }
}

#[derive(Default)]
struct Car {
    /// Our car: its parts as last asked.
    parts: Option<(Instant, u32)>,
    /// A copy: the health it was last brought to, as the game reads it back.
    body: Option<f32>,
    broken: u32,
    wanted: Option<Damage>,
    /// When it was last brought back from what it took here.
    healed: Option<Instant>,
}

/// A copy is brought back to its owner's health at most this often.
const HEAL_EVERY: Duration = Duration::from_secs(2);
static SETS: AtomicU64 = AtomicU64::new(0);

/// `mod sixm damage`: how often a car's health was written.
pub fn report() -> String {
    let (cars, behind) = with(|c| (c.len(), c.values().filter(|c| c.healed.is_some()).count()));
    format!("{} cars followed, {behind} ever brought back, health written {} times", cars, SETS.load(Ordering::Relaxed))
}

static CARS: Mutex<Option<HashMap<Guid, Car>>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut HashMap<Guid, Car>) -> R) -> R {
    f(CARS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

pub fn clear() {
    with(|c| c.clear());
}

fn float(m: &Mod, native: u64, car: Guid) -> Option<f32> {
    m.call(native, &Args::new().guid(car)).map(|r| r.float())
}

fn body(m: &Mod, car: Guid) -> Option<f32> {
    float(m, n::GET_VEHICLE_BODY_HEALTH, car)
}

/// Makes the car's body read `want`. The game reads back 0.2 + 0.8 of what
/// is set (checked live).
///
/// Each call makes the title keep a 6 KB record (title+0x1D68D90), for good
/// as far as seen: only for a real change, and never every tick. A copy that
/// did not heal was set again each tick and the title ran out of memory
/// (its stop at title+0x22106E0 under this call, 2026-12-12).
fn set_body(m: &Mod, car: Guid, want: f32) {
    if body(m, car).is_some_and(|now| (now - want).abs() < HURT / 2.0) {
        return;
    }
    SETS.fetch_add(1, Ordering::Relaxed);
    m.call(n::SET_VEHICLE_BODY_HEALTH, &Args::new().guid(car).float(((want - 0.2) / 0.8).clamp(0.0, 1.0)));
}

fn exploded(m: &Mod, car: Guid) -> bool {
    m.call(n::IS_ENTITY_DEAD, &Args::new().guid(car)).is_some_and(|r| r.bool())
}

fn parts(m: &Mod, car: Guid) -> u32 {
    let mut p = 0;
    for w in 0..WINDOWS {
        if m.call(n::IS_VEHICLE_WINDOW_INTACT, &Args::new().guid(car).int(w.into())).is_some_and(|r| !r.bool()) {
            p |= 1 << w;
        }
    }
    for d in 0..world::DOORS {
        if m.call(n::_IS_VEHICLE_DOOR_BROKEN, &Args::new().guid(car).int(d.into())).is_some_and(|r| r.bool()) {
            p |= 1 << (DOORS_AT + u32::from(d));
        }
    }
    p
}

/// Our car's damage, for [`PlayerState::aim`] of its state.
pub fn of(m: &Mod, car: Guid) -> [f32; 3] {
    let Some(body) = body(m, car) else { return [0.0; 3] };
    let kept = with(|c| c.get(&car).and_then(|c| c.parts).filter(|(at, _)| at.elapsed() < PARTS_EVERY));
    let mut p = kept.map_or_else(
        || {
            let p = parts(m, car);
            with(|c| c.entry(car).or_default().parts = Some((Instant::now(), p)));
            p
        },
        |(_, p)| p,
    );
    if exploded(m, car) {
        p |= EXPLODED;
    }
    Damage { body, parts: p }.pack()
}

pub fn wrecked(s: &PlayerState) -> bool {
    Damage::unpack(s).is_some_and(|d| d.parts & EXPLODED != 0)
}

fn replica_body(d: Damage) -> f32 {
    // Do not propagate a lethal body value onto a local physics replica.
    if d.parts & EXPLODED != 0 { 0.35 } else { d.body.max(0.35) }
}

/// Brings our copy `car` to the damage in its sender's state `s`.
pub fn follow(m: &Mod, car: Guid, s: &PlayerState) {
    let Some(d) = Damage::unpack(s) else { return };
    let (was, broken) = with(|c| {
        let c = c.entry(car).or_default();
        (c.wanted, c.broken)
    });
    if was == Some(d) {
        return;
    }
    let new = d.parts & !broken;
    for w in 0..WINDOWS {
        if new & 1 << w != 0 && m.call(n::IS_VEHICLE_WINDOW_INTACT, &Args::new().guid(car).int(w.into())).is_some_and(|r| r.bool()) {
            m.call(n::REMOVE_VEHICLE_WINDOW, &Args::new().guid(car).int(w.into()));
        }
    }
    if new >> DOORS_AT & ((1 << world::DOORS) - 1) != 0 {
        // A copy is kept from breaking; its doors come off only for this.
        m.call(n::SET_VEHICLE_CAN_BREAK, &Args::new().guid(car).bool(true));
        for door in 0..world::DOORS {
            if new & 1 << (DOORS_AT + u32::from(door)) != 0 {
                m.call(n::SET_VEHICLE_DOOR_BROKEN, &Args::new().guid(car).int(door.into()).bool(false));
            }
        }
        m.call(n::SET_VEHICLE_CAN_BREAK, &Args::new().guid(car).bool(false));
    }
    // Show the damaged wreck without generating a second physics blast on
    // this client. Replica replacements can see the same terminal snapshot.
    set_body(m, car, replica_body(d));
    if d.parts & EXPLODED != 0 && broken & EXPLODED == 0 {
        crate::stats::event("ev=replica_wreck_no_blast".to_owned());
    }
    let read = body(m, car);
    with(|c| {
        let c = c.entry(car).or_default();
        (c.wanted, c.body, c.broken) = (Some(d), read, broken | d.parts);
    });
}

/// Health our player took off the copy `car` since last asked, to send its
/// owner; the copy is put back to the owner's.
pub fn taken(m: &Mod, car: Guid) -> Option<i32> {
    let (was, wanted) = with(|c| c.get(&car).map(|c| (c.body, c.wanted)))?;
    let (was, wanted) = (was?, wanted?);
    if wanted.parts & EXPLODED != 0 {
        return None;
    }
    let now = body(m, car)?;
    let lost = was - now;
    if lost < HURT {
        return None;
    }
    // Knocks the copy takes from being pushed along are not ours.
    let me = game::player_ped(m)?;
    let ours = world::damaged_by(m, car, me) || world::vehicle_of(m, me).is_some_and(|v| world::damaged_by(m, car, v));
    world::clear_damage(m, car);
    // From here on, only what it loses next counts, whether it heals or not.
    let heal = with(|c| {
        let c = c.get_mut(&car)?;
        c.body = Some(now);
        let due = c.healed.is_none_or(|at| at.elapsed() >= HEAL_EVERY);
        if due { c.healed = Some(Instant::now()) }
        Some(due)
    });
    if heal == Some(true) {
        set_body(m, car, replica_body(wanted));
        let read = body(m, car);
        with(|c| if let Some(c) = c.get_mut(&car) { c.body = read });
    }
    ours.then(|| (lost * WHOLE).round() as i32)
}

/// Another player took `damage` (thousandths) off our car's body.
pub fn hurt(m: &Mod, car: Guid, damage: i32) {
    if let Some(h) = body(m, car) {
        set_body(m, car, h - damage as f32 / WHOLE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_replica_snapshots_never_write_lethal_body_health() {
        let d = Damage { body: 0.0, parts: EXPLODED };
        assert_eq!(replica_body(d), 0.35);
        assert_eq!(replica_body(Damage { parts: 0, ..d }), 0.35);
        assert_eq!(replica_body(Damage { body: 0.7, parts: 0 }), 0.7);
        let state = PlayerState { aim: d.pack(), ..PlayerState::default() };
        assert!(wrecked(&state));
        assert!(!wrecked(&PlayerState::default()));
    }

    #[test]
    fn damage_rides_in_a_cars_state() {
        let d = Damage { body: 0.625, parts: 0b101 | EXPLODED };
        let s = PlayerState { aim: d.pack(), ..PlayerState::default() };
        assert_eq!(Damage::unpack(&s), Some(d));
        // No damage sent, or a place aimed at, is not damage.
        assert_eq!(Damage::unpack(&PlayerState::default()), None);
        assert_eq!(Damage::unpack(&PlayerState { flags: flags::AIMING, ..s }), None);
    }
}
