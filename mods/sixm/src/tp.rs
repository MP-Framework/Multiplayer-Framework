//! `/tp <player>`: puts you beside another player.
//!
//! The ground far away is not loaded when you arrive, so you are held in the
//! air for a moment while it streams in, then set down.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use larp_mod_api::{Args, Guid, Mod, Vector3, game, natives as n};

use crate::{net, world};

/// How long you are held while the ground loads.
const HOLD: Duration = Duration::from_millis(2500);

struct Held {
    entity: Guid,
    to: Vector3,
    since: Instant,
}

static HELD: Mutex<Option<Held>> = Mutex::new(None);

fn held() -> std::sync::MutexGuard<'static, Option<Held>> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

fn freeze(m: &Mod, entity: Guid, on: bool) {
    m.call(n::FREEZE_ENTITY_POSITION, &Args::new().guid(entity).bool(on));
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
    let me = game::player_ped(m).ok_or("no player")?;
    // A driver takes the car along; a passenger gets out of it.
    let entity = match world::vehicle_of(m, me) {
        Some(car) if world::seat_of(m, me, car) == Some(-1) => car,
        _ => me,
    };
    let to = Vector3::new(s.pos[0] + 2.0, s.pos[1], s.pos[2] + 0.5);
    m.call(n::REQUEST_COLLISION_AT_COORD, &Args::new().vector(to));
    world::set_coords(m, entity, to).ok_or("the teleport failed")?;
    freeze(m, entity, true);
    if let Some(old) = held().replace(Held { entity, to, since: Instant::now() })
        && old.entity != entity
    {
        freeze(m, old.entity, false);
    }
    Ok(format!("teleported to {} (#{})", player.name, player.id))
}

/// A `/tp` typed in chat, kept for [`tick`].
static ASKED: Mutex<Option<String>> = Mutex::new(None);

/// Asks for [`go`] at the next tick: for a caller that holds the connection,
/// which `go` locks too (calling it there hung the game).
pub fn ask(who: &str) {
    *ASKED.lock().unwrap_or_else(PoisonError::into_inner) = Some(who.to_owned());
}

/// Does an asked teleport, and lets go once the ground has had time to load.
pub fn tick(m: &Mod) {
    let asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(who) = asked {
        match go(m, &who) {
            Ok(done) => m.notify(&done, 3000),
            Err(e) => m.notify(&e, 4000),
        }
    }
    let mut held = held();
    let Some(h) = held.as_ref() else { return };
    m.call(n::REQUEST_COLLISION_AT_COORD, &Args::new().vector(h.to));
    if h.since.elapsed() >= HOLD {
        world::set_coords(m, h.entity, h.to);
        freeze(m, h.entity, false);
        *held = None;
    }
}
