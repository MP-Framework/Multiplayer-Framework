//! Phase C: the world's people, shared (`REPLICATION.md`).
//!
//! Players near each other share one population: the server names a leader
//! for each group ([`View::population_leader`]), the earliest of them. The
//! leader's game runs its people as always and shares those near it: each
//! becomes an [`ObjectKind::Ped`] object, ours, whose state we send ten times
//! a second. Every other game in the group turns its own population off
//! (density 0 each frame, and its own people near the player deleted) and
//! shows clones of the leader's ([`crate::puppets::tick_npcs`]). A hit on a
//! clone is an impact for the leader's game, which applies it to the real
//! one through the game's own damage path, so the NPC reacts (flees,
//! fights back, falls) as it would to anyone, and everyone sees that.
//!
//! An NPC whose owner leaves goes to a player near it: that game's clone
//! becomes the real one (let loose to wander), and it sends from then on.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use larp_mod_api::natives as n;
use larp_mod_api::{Args, Guid, Mod, Vector3, game};
use larp_net::{Client, EntityRef, Impact, ObjectKind, PlayerState, View, flags};

use crate::{puppets, world};

/// How often the leader looks for people to share, and a follower for its
/// own people to clear.
const SCAN_EVERY: Duration = Duration::from_secs(1);
/// The most of our own people a follower clears in one look.
const CLEAR_MOST: usize = 6;
/// How often an NPC's state goes out.
const SEND_EVERY: Duration = Duration::from_millis(100);
/// People within this (m) of our player are shared.
const SHARE_RADIUS: f32 = 90.0;
/// A shared NPC farther than this (m) from our player goes.
const KEEP_RADIUS: f32 = 150.0;
/// A share the server did not answer by then is given up.
const PENDING_WAIT: Duration = Duration::from_secs(5);
/// The most NPCs we share at once (the server allows 48).
const MAX_SHARED: usize = 40;
/// A dead NPC is shared this long, then let go.
const DEAD_KEEP: Duration = Duration::from_secs(20);

struct Mine {
    guid: Guid,
    last_sent: Option<Instant>,
    dead_since: Option<Instant>,
}

#[derive(Default)]
struct Npcs {
    next_tag: u32,
    /// Shares asked for, by tag: the ped and when.
    pending: HashMap<u32, (Guid, Instant)>,
    /// Our shared NPCs, by object id.
    mine: BTreeMap<u32, Mine>,
    scanned: Option<Instant>,
    seq: u32,
    start: Option<Instant>,
    /// Our own people cleared as a follower, NPCs taken over, shares made.
    cleared: u32,
    taken: u32,
    shared: u32,
}

static NPCS: Mutex<Option<Npcs>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Npcs) -> R) -> R {
    let mut g = NPCS.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Npcs::default))
}

/// Whether `g` is one of our shared NPCs (or asked to be).
pub fn is_shared(g: Guid) -> bool {
    with(|s| s.mine.values().any(|m| m.guid == g) || s.pending.values().any(|(p, _)| *p == g))
}

/// Forgets every share (disconnected). The people stay: they are the game's.
pub fn clear() {
    with(|s| *s = Npcs::default());
}

/// People around `here`: the closest to each of a set of spots in rings
/// around it, turned a little each look so none is missed for long.
///
/// Not `GET_PED_NEARBY_PEDS`: the script array it makes corrupted the
/// title's script memory, crashing games in its sweep (title+0x558F1EA,
/// 2026-12-08: within 15 s of following a crowd; without it, none).
fn people_around(m: &Mod, here: Vector3, turn: f32) -> Vec<Guid> {
    /// (ring's distance, spots on it, how far each spot looks), metres.
    const RINGS: [(f32, u8, f32); 6] = [(4.0, 4, 5.0), (11.0, 8, 6.0), (21.0, 10, 8.0), (34.0, 12, 10.0), (52.0, 14, 12.0), (75.0, 16, 16.0)];
    let mut found: Vec<Guid> = Vec::new();
    for (distance, spots, reach) in RINGS {
        for i in 0..spots {
            let angle = (f32::from(i) + turn) / f32::from(spots) * std::f32::consts::TAU;
            let mut at = here;
            at.x += distance * angle.cos();
            at.y += distance * angle.sin();
            if let Some(g) = world::closest_ped(m, at, reach)
                && !found.contains(&g)
            {
                found.push(g);
            }
        }
    }
    found
}

fn is(m: &Mod, native: u64, g: Guid) -> bool {
    m.call(native, &Args::new().guid(g)).is_some_and(|r| r.bool())
}

/// Anyone of the game's own that a mission, a mod or sixm has no claim on.
fn ambient(m: &Mod, g: Guid, player: Guid) -> bool {
    g != player
        && !puppets::is_puppet(g)
        && !crate::objects::is_object(g)
        && !crate::is_ours(g)
        && !is_shared(g)
        && world::exists(m, g)
        && !is(m, n::IS_ENTITY_A_MISSION_ENTITY, g)
        && !game::in_any_vehicle(m, g).unwrap_or(true)
}

/// Deletes one of the game's own people (it must be made the script's first).
fn delete_ambient(m: &Mod, g: Guid) {
    m.call(n::SET_ENTITY_AS_MISSION_ENTITY, &Args::new().guid(g).bool(true).bool(true));
    world::delete(m, g, false);
}

fn state_of(m: &Mod, g: Guid, seq: u32, time: u32) -> Option<PlayerState> {
    let c = game::coords(m, g)?;
    let v = world::velocity(m, g);
    let mut f = world::move_flags(m, g);
    if world::is_ragdoll(m, g) {
        f |= flags::RAGDOLL;
    }
    if world::is_dead(m, g) {
        f |= flags::DEAD;
    }
    Some(PlayerState {
        seq,
        time,
        pos: [c.x, c.y, c.z],
        heading: world::heading(m, g).unwrap_or(0.0),
        speed: world::speed(m, g),
        velocity: [v.x, v.y, v.z],
        health: world::health(m, g).unwrap_or(0).clamp(0, i32::from(i16::MAX)) as i16,
        flags: f,
        weapon: world::weapon(m, g),
        model: world::model_of(m, g).unwrap_or(0),
        ..PlayerState::default()
    })
}

/// Every tick while connected.
pub fn tick(m: &Mod, client: &Client, view: &View) {
    let Some(me) = view.id else { return };
    if !world::screen_faded_in(m) {
        return;
    }
    let Some(player) = game::player_ped(m) else { return };
    let Some(here) = game::coords(m, player) else { return };
    crate::parked::note_used(m, player);
    let follower = view.population_leader.is_some();
    // The story's people stay: another game's are not put in their place.
    if follower && crate::story::active(m) {
        return;
    }
    let now = Instant::now();
    if follower {
        // Someone else's game runs the people here: ours are off.
        world::no_ambient_this_frame(m);
    }

    // Our objects: shares answered, NPCs handed to us, and what went.
    let ours: Vec<(u32, u32)> = view.objects.values().filter(|o| o.kind == ObjectKind::Ped && o.owner == me).map(|o| (o.id, o.tag)).collect();
    for (id, tag) in &ours {
        if with(|s| s.mine.contains_key(id)) {
            continue;
        }
        if let Some((guid, _)) = with(|s| s.pending.remove(tag)) {
            with(|s| s.mine.insert(*id, Mine { guid, last_sent: None, dead_since: None }));
            continue;
        }
        // Handed to us (its owner left): our clone is the real one now.
        match puppets::take_npc(*id) {
            Some(guid) if world::exists(m, guid) => {
                world::block_events(m, guid, false);
                world::end_tasks(m, guid);
                m.call(n::TASK_WANDER_STANDARD, &Args::new().guid(guid).float(10.0).int(10));
                with(|s| {
                    s.mine.insert(*id, Mine { guid, last_sent: None, dead_since: None });
                    s.taken += 1;
                });
                m.log(&format!("npcs: object {id} handed to us; its clone runs on its own now"));
            }
            _ => client.remove_object(*id),
        }
    }
    // Ours no more (the server took it away): forget it.
    with(|s| s.mine.retain(|id, _| ours.iter().any(|(o, _)| o == id)));
    with(|s| s.pending.retain(|_, (_, at)| at.elapsed() < PENDING_WAIT));

    // Shares only matter while someone shows them: a follower, or a leader
    // with no one following, lets its own go.
    let sharing = !follower && view.population_followers > 0;
    let start = with(|s| *s.start.get_or_insert(now));
    let mine: Vec<(u32, Guid, Option<Instant>, Option<Instant>)> = with(|s| s.mine.iter().map(|(id, x)| (*id, x.guid, x.last_sent, x.dead_since)).collect());
    for (id, g, last_sent, dead_since) in mine {
        let far = game::coords(m, g).is_none_or(|c| c.distance(here) > KEEP_RADIUS);
        let dead = world::is_dead(m, g);
        let stale = dead && dead_since.is_some_and(|t| t.elapsed() > DEAD_KEEP);
        if !sharing || !world::exists(m, g) || far || stale || game::in_any_vehicle(m, g).unwrap_or(false) {
            client.remove_object(id);
            with(|s| s.mine.remove(&id));
            continue;
        }
        if dead && dead_since.is_none() {
            with(|s| s.mine.get_mut(&id).map(|x| x.dead_since = Some(now)));
        }
        if last_sent.is_none_or(|t| t.elapsed() >= SEND_EVERY) {
            let seq = with(|s| {
                s.seq = s.seq.wrapping_add(1);
                s.seq
            });
            if let Some(state) = state_of(m, g, seq, start.elapsed().as_millis() as u32) {
                client.send_object_state(id, state);
            }
            with(|s| s.mine.get_mut(&id).map(|x| x.last_sent = Some(now)));
        }
    }

    if with(|s| s.scanned.is_some_and(|t| t.elapsed() < SCAN_EVERY)) {
        return;
    }
    with(|s| s.scanned = Some(now));
    // A third of the way between spots further each look.
    let turn = (start.elapsed().as_secs() % 3) as f32 / 3.0;
    let people = people_around(m, here, turn);
    crate::parked::scan(m, client, view, here, turn, follower, sharing);
    if follower {
        // Our own people near us go: the leader's clones stand in.
        // A few at a time: all of them at once, just after arriving
        // somewhere, is a lot for a game still loading it.
        for g in people.into_iter().filter(|&g| ambient(m, g, player)).take(CLEAR_MOST) {
            delete_ambient(m, g);
            with(|s| s.cleared += 1);
        }
        return;
    }
    if !sharing {
        return;
    }
    for g in people {
        if with(|s| s.mine.len() + s.pending.len()) >= MAX_SHARED {
            break;
        }
        if !ambient(m, g, player) || world::is_dead(m, g) {
            continue;
        }
        let Some(c) = game::coords(m, g) else { continue };
        if c.distance(here) > SHARE_RADIUS {
            continue;
        }
        let Some(model) = world::model_of(m, g) else { continue };
        let tag = with(|s| {
            s.next_tag = s.next_tag.wrapping_add(1).max(1);
            s.pending.insert(s.next_tag, (g, now));
            s.shared += 1;
            s.next_tag
        });
        client.share(ObjectKind::Ped, model, [c.x, c.y, c.z], world::heading(m, g).unwrap_or(0.0), tag);
    }
}

/// An impact on one of our NPCs (from player `from`, whose puppet here is
/// `source`): the game's own damage path, as for our own ped. False when it
/// is not ours.
pub fn apply(m: &Mod, impact: &Impact, source: Option<Guid>) -> bool {
    let EntityRef::Object(id) = impact.target else { return false };
    let Some(g) = with(|s| s.mine.get(&id).map(|x| x.guid)) else { return false };
    if world::exists(m, g) && !world::is_dead(m, g) {
        let before = world::health(m, g);
        world::apply_damage(m, g, impact.damage, impact.bone, source, impact.weapon);
        m.log(&format!("npcs: object {id} ({g}) took a {:?} for {}: health {before:?} -> {:?}", impact.kind, impact.damage, world::health(m, g)));
    }
    true
}

/// For `mod sixm npcs`.
pub fn report(view: Option<&View>) -> String {
    let Some(view) = view else { return "not connected".into() };
    let theirs = view.objects.values().filter(|o| o.kind == ObjectKind::Ped && Some(o.owner) != view.id).count();
    let who = match view.population_leader {
        Some(l) => format!("following #{l}'s population (ours off)"),
        None => format!("running our own population, {} following", view.population_followers),
    };
    with(|s| {
        let line = format!(
            "{who}; {} NPCs shared ({} asked), {theirs} of others' here; since the start {} shares, {} of ours cleared, {} taken over",
            s.mine.len(),
            s.pending.len(),
            s.shared,
            s.cleared,
            s.taken
        );
        let near: Vec<String> = s.mine.iter().take(8).map(|(id, x)| format!("{id}: {}", x.guid)).collect();
        if near.is_empty() { line } else { format!("{line}\n{}", near.join("\n")) }
    })
}
