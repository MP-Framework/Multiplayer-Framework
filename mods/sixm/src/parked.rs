//! Parked cars, shared with the population (`npcs`): the leader's game shares
//! those standing empty near it, as vehicle objects marked [`PARKED_TAG`];
//! a follower clears its own and shows the leader's. Sitting in one takes it
//! over like any shared car ([`crate::objects`]).

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use larp_mod_api::natives as n;
use larp_mod_api::{Args, Guid, Mod, Vector3, game};
use larp_net::{Client, ObjectKind, PARKED_TAG, View};

use crate::{objects, puppets, world};

/// The most parked cars we share at once.
const MOST: usize = 24;
/// Shared within this (m) of our player; let go beyond [`KEEP`].
const SHARE: f32 = 80.0;
const KEEP: f32 = 140.0;
/// The most of our own a follower clears in one look.
const CLEAR_MOST: usize = 3;
const PENDING_WAIT: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Parked {
    next_tag: u32,
    pending: HashMap<u32, (Guid, Instant)>,
    /// Cars our player has sat in: never cleared.
    used: HashSet<String>,
}

static PARKED: Mutex<Option<Parked>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Parked) -> R) -> R {
    f(PARKED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Parked::default))
}

/// The car we shared as `tag`, once the server has made it an object.
pub fn claim(tag: u32) -> Option<Guid> {
    with(|s| s.pending.remove(&tag)).map(|(g, _)| g)
}

/// Every tick: remembers what our player sits in.
pub fn note_used(m: &Mod, player: Guid) {
    if let Some(v) = world::vehicle_of(m, player) {
        with(|s| s.used.insert(v.to_string()));
    }
}

/// Vehicles around `here`, the closest to spots in rings around it.
fn around(m: &Mod, here: Vector3, turn: f32) -> Vec<Guid> {
    const RINGS: [(f32, u8, f32); 5] = [(5.0, 4, 6.0), (14.0, 8, 8.0), (28.0, 10, 11.0), (46.0, 12, 13.0), (68.0, 14, 16.0)];
    let mut found: Vec<Guid> = Vec::new();
    for (distance, spots, reach) in RINGS {
        for i in 0..spots {
            let angle = (f32::from(i) + turn) / f32::from(spots) * std::f32::consts::TAU;
            let mut at = here;
            at.x += distance * angle.cos();
            at.y += distance * angle.sin();
            if let Some(g) = world::closest_vehicle(m, at, reach, 0)
                && !found.contains(&g)
            {
                found.push(g);
            }
        }
    }
    found
}

/// A car of the game's own standing empty, that nothing of ours claims.
/// Cars a save put there count too: another player's save differs.
fn empty_car(m: &Mod, g: Guid) -> bool {
    !objects::is_object(g)
        && !puppets::is_puppet(g)
        && !crate::is_ours(g)
        && !with(|s| s.used.contains(&g.to_string()) || s.pending.values().any(|(p, _)| *p == g))
        && world::exists(m, g)
        && world::speed(m, g) < 0.3
        && (-1..4).all(|seat| world::ped_in_seat(m, g, seat).is_none())
}

/// Once a second, from the population's tick.
#[allow(clippy::too_many_arguments)]
pub fn scan(m: &Mod, client: &Client, view: &View, here: Vector3, turn: f32, follower: bool, sharing: bool) {
    with(|s| s.pending.retain(|_, (_, at)| at.elapsed() < PENDING_WAIT));
    let mine: Vec<(u32, [f32; 3])> = view
        .objects
        .values()
        .filter(|o| o.kind == ObjectKind::Vehicle && o.tag & PARKED_TAG != 0 && Some(o.owner) == view.id)
        .map(|o| (o.id, view.object_states.get(&o.id).map_or(o.pos, |s| s.0.pos)))
        .collect();
    // Ours that no one needs: off the list, the car staying here.
    for (id, p) in &mine {
        if !sharing || Vector3::new(p[0], p[1], p[2]).distance(here) > KEEP {
            client.remove_object(*id);
        }
    }
    if follower {
        for g in around(m, here, turn).into_iter().filter(|&g| empty_car(m, g)).take(CLEAR_MOST) {
            m.call(n::SET_ENTITY_AS_MISSION_ENTITY, &Args::new().guid(g).bool(true).bool(true));
            world::delete(m, g, true);
        }
        return;
    }
    if !sharing {
        return;
    }
    let mut have = mine.len() + with(|s| s.pending.len());
    for g in around(m, here, turn) {
        if have >= MOST {
            break;
        }
        if !empty_car(m, g) {
            continue;
        }
        let Some(c) = game::coords(m, g) else { continue };
        let Some(model) = world::model_of(m, g) else { continue };
        if c.distance(here) > SHARE {
            continue;
        }
        let tag = with(|s| {
            s.next_tag = (s.next_tag + 1) & !PARKED_TAG;
            let tag = s.next_tag | PARKED_TAG;
            s.pending.insert(tag, (g, Instant::now()));
            tag
        });
        client.share(ObjectKind::Vehicle, model, [c.x, c.y, c.z], world::heading(m, g).unwrap_or(0.0), tag);
        have += 1;
    }
}
