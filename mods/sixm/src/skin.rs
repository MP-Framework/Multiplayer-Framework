//! Playing as another ped (`skin.set` in a server's client script; the `peds`
//! resource is the menu for it).
//!
//! The game's own model change does nothing here (checked live), so as mod
//! menus do: a ped of the model is made where we stand and the player is moved
//! into it. Our own character is hidden where it was, to come back to. The
//! others see the new model: a player's state carries it.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use larp_mod_api::{Args, Guid, Mod, Vector3, game, natives as n};

use crate::{npcs, objects, puppets, world};

/// `CHANGE_PLAYER_PED(player, ped, p2, p3, p4)`; checked live.
const CHANGE_PLAYER_PED: u64 = 0x0AB7_68C9_0340_657C;
/// A model not in, or a ped not made, after this long is given up on.
const WAIT: Duration = Duration::from_secs(10);
const FIND_RADIUS: f32 = 3.0;

#[derive(Clone, Copy)]
enum Ask {
    Become(u64),
    Back,
}

struct Pending {
    model: u64,
    since: Instant,
    /// Where the ped was asked for, and who stood nearest before.
    made: Option<(Vector3, Option<Guid>)>,
}

struct State {
    asked: Option<Ask>,
    pending: Option<Pending>,
    /// Our own character, hidden while we play another.
    own: Option<Guid>,
    /// The model we play as, while not our own.
    model: u64,
    /// When the last change was done: a run of quick ones froze the game for 20 s
    /// and then crashed it (2026-12-09, four changes in 14 s).
    last: Option<Instant>,
}

/// The least time between two changes.
const BETWEEN: Duration = Duration::from_secs(8);

static STATE: Mutex<State> = Mutex::new(State { asked: None, pending: None, own: None, model: 0, last: None });

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Done at the next [`tick`] (a script asks while the connection is locked).
pub fn become_model(model: u64) {
    state().asked = Some(Ask::Become(model));
}

pub fn back() {
    state().asked = Some(Ask::Back);
}

/// The model we play as; `None` as ourselves.
pub fn current() -> Option<u64> {
    let s = state();
    s.own.map(|_| s.model)
}

/// Our hidden character is not one of the crowd, nor a puppet's.
pub fn is_own(g: Guid) -> bool {
    state().own == Some(g)
}

fn shown(m: &Mod, ped: Guid, on: bool) {
    m.call(n::SET_ENTITY_VISIBLE, &Args::new().guid(ped).bool(on).bool(false));
    m.call(n::SET_ENTITY_COLLISION, &Args::new().guid(ped).bool(on).bool(on));
    m.call(n::FREEZE_ENTITY_POSITION, &Args::new().guid(ped).bool(!on));
}

fn take(m: &Mod, ped: Guid) -> bool {
    m.call(CHANGE_PLAYER_PED, &Args::new().int(0).guid(ped).bool(true).bool(false).bool(false));
    game::player_ped(m) == Some(ped)
}

/// Moves the player into `ped` where `from` stands.
fn move_into(m: &Mod, from: Guid, ped: Guid) -> bool {
    let at = game::coords(m, from);
    let heading = world::heading(m, from);
    shown(m, ped, true);
    if !take(m, ped) {
        return false;
    }
    if let (Some(at), Some(h)) = (at, heading) {
        world::set_coords(m, ped, at);
        world::set_heading(m, ped, h);
    }
    true
}

/// Back into our own character; the ped we played goes.
fn restore(m: &Mod, unloading: bool) {
    let Some(own) = state().own else { return };
    let Some(now) = game::player_ped(m) else { return };
    if now == own || !world::exists(m, own) {
        state().own = None;
        return;
    }
    if !crate::protection::drain(m) && !unloading {
        state().asked = Some(Ask::Back);
        return;
    }
    if move_into(m, now, own) {
        state().own = None;
        shown(m, now, false);
        world::delete(m, now, false);
    } else {
        shown(m, own, false);
        crate::ui::notify(&m, "could not switch back", 4000);
    }
}

/// Back to ourselves at once (the mod is going).
pub fn stop(m: &Mod) {
    state().pending = None;
    restore(m, true);
}

/// Moves an asked change on.
pub fn tick(m: &Mod) {
    let asked = state().asked.take();
    match asked {
        Some(Ask::Back) => {
            state().pending = None;
            restore(m, false);
        }
        Some(Ask::Become(model)) => {
            if state().last.is_some_and(|at| at.elapsed() < BETWEEN) {
                crate::ui::notify(&m, "wait a few seconds between ped changes", 3000);
                crate::stats::event("ev=skin_too_fast".into());
            } else if world::model_valid(m, model) {
                state().pending = Some(Pending { model, since: Instant::now(), made: None });
            } else {
                crate::ui::notify(&m, "the game has no such ped", 4000);
            }
        }
        None => {}
    }
    let Some(mut p) = state().pending.take() else { return };
    let Some(player) = game::player_ped(m) else { return };
    if p.since.elapsed() > WAIT {
        crate::ui::notify(&m, "that ped did not appear", 4000);
        return;
    }
    // Not in a car: the new ped would be left outside it.
    if game::in_any_vehicle(m, player).unwrap_or(true) || world::is_dead(m, player) {
        crate::ui::notify(&m, "get on your feet first", 4000);
        return;
    }
    match p.made {
        None => {
            if world::load_model(m, p.model)
                && let Some((mut at, heading)) = world::ahead_of(m, player, 1.0)
            {
                at.z += 0.5;
                let before = world::closest_ped(m, at, FIND_RADIUS);
                if world::request_ped(m, p.model, at, heading) {
                    p.made = Some((at, before));
                }
            }
        }
        Some((at, before)) => {
            let new = world::closest_ped(m, at, FIND_RADIUS).filter(|&g| {
                Some(g) != before && g != player && !puppets::is_puppet(g) && !objects::is_object(g) && !npcs::is_shared(g) && world::model_of(m, g) == Some(p.model)
            });
            if let Some(ped) = new {
                if !crate::protection::drain(m) {
                    state().pending = Some(p);
                    return;
                }
                m.call(n::SET_ENTITY_AS_MISSION_ENTITY, &Args::new().guid(ped).bool(true).bool(true));
                let health = world::health(m, player);
                let most = m.call(n::GET_PED_MAX_HEALTH, &Args::new().guid(player)).map(|r| r.int()).filter(|&h| h > 0);
                if !move_into(m, player, ped) {
                    world::delete(m, ped, false);
                    crate::ui::notify(&m, "the game did not switch", 4000);
                    return;
                }
                // A made ped holds very little (10): ours first, or the health
                // is capped at its own.
                if let Some(most) = most {
                    m.call(n::SET_PED_MAX_HEALTH, &Args::new().guid(ped).int(most));
                }
                if let Some(h) = health {
                    world::set_health(m, ped, h);
                }
                state().model = p.model;
                state().last = Some(Instant::now());
                crate::stats::event("ev=skin_changed".into());
                let first = state().own.is_none();
                if first {
                    state().own = Some(player);
                    shown(m, player, false);
                } else {
                    shown(m, player, false);
                    world::delete(m, player, false);
                }
                m.log(&format!("skin: now {:x} ({ped})", p.model));
                return;
            }
        }
    }
    state().pending = Some(p);
}
