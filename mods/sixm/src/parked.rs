//! Empty cars, shared with the people (`npcs`): a game shares those in the
//! spots it is in charge of, as vehicle objects marked [`PARKED_TAG`], and
//! clears its own elsewhere. Sitting in one takes it over like any shared car
//! ([`crate::objects`]).

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use larp_mod_api::natives as n;
use larp_mod_api::{Args, Guid, Mod, Vector3, game};
use larp_net::{Client, ObjectKind, PARKED_TAG, View};

use crate::{objects, puppets, world};

/// The most parked cars we share at once.
const MOST: usize = 80;
/// Shared within this (m) of our player.
const SHARE: f32 = 180.0;
/// The most of our own cleared in one look.
const CLEAR_MOST: usize = 10;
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

/// Whether `tag` is a share of ours still to be claimed.
pub fn awaits(tag: u32) -> bool {
    with(|s| s.pending.contains_key(&tag))
}

/// Every tick: remembers what our player sits in.
pub fn note_used(m: &Mod, player: Guid) {
    if let Some(v) = world::vehicle_of(m, player) {
        with(|s| s.used.insert(v.to_string()));
    }
}

/// A car of the game's own with nobody in it (standing, or background traffic
/// moving without a driver), that nothing of ours claims.
/// Cars a save put there count too: another player's save differs.
fn empty_car(m: &Mod, g: Guid) -> bool {
    !objects::is_object(g)
        && !puppets::is_puppet(g)
        && !crate::is_ours(g)
        && !with(|s| s.used.contains(&g.to_string()) || s.pending.values().any(|(p, _)| *p == g))
        && world::exists(m, g)
        // Made by a script (a clone on its way, a mission's car): not ours to take.
        && !m.call(n::IS_ENTITY_A_MISSION_ENTITY, &Args::new().guid(g)).is_some_and(|r| r.bool())
        && (-1..4).all(|seat| world::ped_in_seat(m, g, seat).is_none())
}

/// From the population's tick. `together`: someone is near enough to share
/// with; `ours_at`: whether a spot is in our charge; `seen`: whether another
/// player is near enough to see it.
pub fn scan(m: &Mod, client: &Client, view: &View, together: bool, ours_at: &dyn Fn(Vector3) -> bool, seen: &dyn Fn(Vector3) -> bool) {
    with(|s| s.pending.retain(|_, (_, at)| at.elapsed() < PENDING_WAIT));
    let mine: Vec<(u32, [f32; 3])> = view
        .objects
        .values()
        .filter(|o| o.kind == ObjectKind::Vehicle && o.tag & PARKED_TAG != 0 && Some(o.owner) == view.id)
        .map(|o| (o.id, view.object_states.get(&o.id).map_or(o.pos, |s| s.0.pos)))
        .collect();
    // Ours that no one needs: off the list, the car staying here.
    for (id, p) in &mine {
        if !seen(Vector3::new(p[0], p[1], p[2])) {
            client.remove_object(*id);
        }
    }
    if !together {
        return;
    }
    let mut have = mine.len() + with(|s| s.pending.len());
    let mut cleared = 0;
    // Nearest first: what the cap leaves out is the farthest.
    let here = game::player_ped(m).and_then(|p| game::coords(m, p)).unwrap_or_default();
    let mut all: Vec<(f32, Guid, Vector3)> = crate::pool::vehicles().unwrap_or_default().into_iter().filter_map(|g| game::coords(m, g).map(|c| (c.distance(here), g, c))).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let theirs = crate::npcs::others_cars(view);
    for (far, g, c) in all {
        if !empty_car(m, g) || world::model_of(m, g).is_some_and(|model| puppets::on_its_way(model, c)) {
            continue;
        }
        if !ours_at(c) || crate::npcs::taken(&theirs, c) {
            if cleared < CLEAR_MOST && crate::npcs::clearing() {
                crate::npcs::delete_car(m, g);
                cleared += 1;
            }
            continue;
        }
        if far > SHARE || !seen(c) {
            continue;
        }
        if have >= MOST {
            // What the others cannot be shown we do not keep either.
            if cleared < CLEAR_MOST && crate::npcs::clearing() {
                crate::npcs::delete_car(m, g);
                cleared += 1;
            }
            continue;
        }
        let Some(model) = world::model_of(m, g) else { continue };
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

/// `mod sixm vehicles`: what the game's vehicles are to us.
pub fn report(m: &Mod) -> String {
    let here = game::player_ped(m).and_then(|p| game::coords(m, p)).unwrap_or_default();
    let (mut total, mut exists, mut near, mut mission, mut moving, mut taken, mut empty) = (0, 0, 0, 0, 0, 0, 0);
    for g in crate::pool::vehicles().unwrap_or_default() {
        total += 1;
        if !world::exists(m, g) {
            continue;
        }
        exists += 1;
        if game::coords(m, g).is_some_and(|c| c.distance(here) < 150.0) {
            near += 1;
        }
        if m.call(n::IS_ENTITY_A_MISSION_ENTITY, &Args::new().guid(g)).is_some_and(|r| r.bool()) {
            mission += 1;
        } else if world::speed(m, g) >= 0.3 {
            moving += 1;
        } else if (-1..4).any(|seat| world::ped_in_seat(m, g, seat).is_some()) {
            taken += 1;
        } else {
            empty += 1;
        }
    }
    format!("{total} vehicles, {exists} exist, {near} within 150 m; {mission} a script's, {moving} moving, {taken} with someone in, {empty} empty")
}
