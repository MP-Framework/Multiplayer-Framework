//! `/tp <player>`: puts you beside another player.
//!
//! Arriving somewhere far at once makes the game load it all while still
//! holding where you were, which often crashed it. So the trip is in stages,
//! held still: high above where you are (the ground there is let go), then
//! high above where you are going (it loads from far, a little at a time),
//! then down. Others' puppets, cars and people are not made meanwhile.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use larp_mod_api::{Args, Guid, Mod, Vector3, game, natives as n};

use crate::{net, world};

/// How high above the ground the trip goes (m).
const HIGH: f32 = 600.0;
/// How long above where we were, above where we go, and set down there
/// before we are let go.
const LEAVE: Duration = Duration::from_secs(3);
const APPROACH: Duration = Duration::from_secs(5);
const LAND: Duration = Duration::from_millis(2500);
/// After landing, how long before others' things are made again.
const SETTLE: Duration = Duration::from_secs(6);
/// A trip shorter than this (m) goes straight there.
const NEAR: f32 = 150.0;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Leaving,
    Above,
    Landing,
    Settling,
}

struct Held {
    entity: Guid,
    to: Vector3,
    stage: Stage,
    since: Instant,
}

static HELD: Mutex<Option<Held>> = Mutex::new(None);

fn held() -> std::sync::MutexGuard<'static, Option<Held>> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

fn freeze(m: &Mod, entity: Guid, on: bool) {
    m.call(n::FREEZE_ENTITY_POSITION, &Args::new().guid(entity).bool(on));
}

/// Whether a teleport is under way.
pub fn busy() -> bool {
    held().is_some()
}

/// Lets go at once (the mod is going).
pub fn stop(m: &Mod) {
    if let Some(h) = held().take()
        && h.stage != Stage::Settling
    {
        world::set_coords(m, h.entity, h.to);
        freeze(m, h.entity, false);
    }
}

fn high(at: Vector3) -> Vector3 {
    Vector3::new(at.x, at.y, at.z + HIGH)
}

/// Goes to the player named by `who`: an id (`2`, `#2`) or the start of a name.
pub fn go(m: &Mod, who: &str) -> Result<String, String> {
    if who.is_empty() {
        return Err("tp <player name or #id>".into());
    }
    let v = net::view().ok_or("not connected")?;
    let want = who.to_lowercase();
    let by_id = who.trim_start_matches('#').parse::<u32>().ok().and_then(|id| v.players.get(&id));
    let mut named = v.players.values().filter(|p| p.name.to_lowercase().starts_with(&want));
    let player = match by_id {
        Some(p) => p,
        None => {
            let first = named.next().ok_or_else(|| format!("no player `{who}`"))?;
            if named.next().is_some() {
                return Err(format!("more than one player starts with `{who}`: use their #id"));
            }
            first
        }
    };
    let (s, _) = v.states.get(&player.id).ok_or("no position from them yet")?;
    if busy() {
        return Err("still teleporting".into());
    }
    let to = Vector3::new(s.pos[0] + 2.0, s.pos[1], s.pos[2] + 0.5);
    start(m, to, &format!("#{}", player.id))?;
    Ok(format!("teleporting to {} (#{})", player.name, player.id))
}

/// Sets off to `to`.
fn start(m: &Mod, to: Vector3, what: &str) -> Result<(), String> {
    if busy() {
        return Err("still teleporting".into());
    }
    let me = game::player_ped(m).ok_or("no player")?;
    // A driver takes the car along; a passenger gets out of it.
    let entity = match world::vehicle_of(m, me) {
        Some(car) if world::seat_of(m, me, car) == Some(-1) => car,
        _ => me,
    };
    let from = game::coords(m, entity).ok_or("no position")?;
    let (stage, first) = if from.distance(to) < NEAR { (Stage::Landing, to) } else { (Stage::Leaving, high(from)) };
    world::set_coords(m, entity, first).ok_or("the teleport failed")?;
    freeze(m, entity, true);
    // Puppets go before the ground under them does; they are made again after.
    if stage == Stage::Leaving {
        crate::puppets::clear(m);
    }
    *held() = Some(Held { entity, to, stage, since: Instant::now() });
    m.log(&format!("tp: to {what} at {to}, {:.0} m away", from.distance(to)));
    Ok(())
}

/// A place a server's script asked for, kept for [`tick`].
static PLACE: Mutex<Option<Vector3>> = Mutex::new(None);

pub fn ask_at(x: f32, y: f32, z: f32) {
    *PLACE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Vector3::new(x, y, z));
}

/// Whether a teleport is asked for or under way.
pub fn pending() -> bool {
    PLACE.lock().unwrap_or_else(PoisonError::into_inner).is_some() || busy()
}

/// A `/tp` typed in chat, kept for [`tick`].
static ASKED: Mutex<Option<String>> = Mutex::new(None);

/// Asks for [`go`] at the next tick: for a caller that holds the connection,
/// which `go` locks too (calling it there hung the game).
pub fn ask(who: &str) {
    *ASKED.lock().unwrap_or_else(PoisonError::into_inner) = Some(who.to_owned());
}

/// Does an asked teleport, and moves one under way on.
pub fn tick(m: &Mod) {
    let asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(who) = asked {
        match go(m, &who) {
            Ok(done) => m.notify(&done, 3000),
            Err(e) => m.notify(&e, 4000),
        }
    }
    let place = PLACE.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(to) = place
        && let Err(e) = start(m, to, "a place")
    {
        m.notify(&e, 4000);
    }
    let mut held = held();
    let Some(h) = held.as_mut() else { return };
    if matches!(h.stage, Stage::Above | Stage::Landing) {
        m.call(n::REQUEST_COLLISION_AT_COORD, &Args::new().vector(h.to));
    }
    let wait = match h.stage {
        Stage::Leaving => LEAVE,
        Stage::Above => APPROACH,
        Stage::Landing => LAND,
        Stage::Settling => SETTLE,
    };
    if h.since.elapsed() < wait {
        return;
    }
    h.since = Instant::now();
    match h.stage {
        Stage::Leaving => {
            world::set_coords(m, h.entity, high(h.to));
            h.stage = Stage::Above;
        }
        Stage::Above => {
            world::set_coords(m, h.entity, h.to);
            h.stage = Stage::Landing;
        }
        Stage::Landing => {
            world::set_coords(m, h.entity, h.to);
            freeze(m, h.entity, false);
            h.stage = Stage::Settling;
            m.log("tp: there");
        }
        Stage::Settling => *held = None,
    }
}
