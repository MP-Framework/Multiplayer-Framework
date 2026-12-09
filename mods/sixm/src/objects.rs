//! Phase 3: shared objects (cars players spawn), on the game's side.
//!
//! The server keeps the list and who owns each ([`larp_net::NetObject`]).
//! Every game has a vehicle for each. The owner's game leaves its vehicle to
//! the game's physics (and whoever drives it) and sends its state 20 times
//! a second; every other game pushes its copy along those states the way a
//! puppet's car is pushed. Sitting in a copy's driver's seat asks the server
//! for it; the server also hands an object on when its owner leaves or goes
//! far from it. A new owner's game already has the vehicle, so nothing is
//! made again: it just starts sending.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use larp_mod_api::{Guid, Mod, Vector3, game};
use larp_net::{Client, EntityRef, Impact, ImpactKind, PlayerState, View};

use crate::puppets::{self, Slot};
use crate::world;

const SEND_EVERY: Duration = Duration::from_millis(50);
const TAKE_EVERY: Duration = Duration::from_secs(1);

struct Local {
    slot: Slot,
    last_sent: Option<Instant>,
    asked_take: Option<Instant>,
    /// Whose it was last tick, to log a change of hands.
    owner: u32,
    generation: u64,
    seq: u32,
    last_trace: Option<Instant>,
    peak_gap_ms: u32,
    published: u32,
    doing: &'static str,
    /// A parked car (`crate::parked`): ours stays when the object goes.
    parked: bool,
    steered: Option<Instant>,
    /// For steering another's (see [`puppets::steer_copy`]).
    copied: puppets::Copied,
}

struct Objects {
    by_id: BTreeMap<u32, Local>,
    start: Option<Instant>,
}

static OBJECTS: Mutex<Objects> = Mutex::new(Objects { by_id: BTreeMap::new(), start: None });

fn objects() -> std::sync::MutexGuard<'static, Objects> {
    OBJECTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether `g` is a shared object's vehicle here.
pub fn is_object(g: Guid) -> bool {
    shared_id(g).is_some()
}

/// Resolve only the exact local handle; same-model neighbours are not interchangeable.
pub fn shared_id(g: Guid) -> Option<u32> {
    objects().by_id.iter().find_map(|(&id, l)| (l.slot.guid() == Some(g)).then_some(id))
}

/// Shared objects' vehicles here with their owners and models, for puppets
/// to sit in.
pub fn vehicles(view: &View) -> Vec<(u32, Guid, u64, u32)> {
    let o = objects();
    view.objects.values().filter_map(|n| o.by_id.get(&n.id).and_then(|l| l.slot.guid()).map(|g| (n.owner, g, n.model, n.id))).collect()
}

/// Deletes every object's vehicle here (disconnected, or the mod going).
pub fn clear(m: &Mod) {
    let all: Vec<Local> = std::mem::take(&mut objects().by_id).into_values().collect();
    for l in all {
        // A parked car we run is the game's own: it stays.
        if let Some(g) = l.slot.guid()
            && !(l.parked && l.doing == "ours")
        {
            crate::puppets::retire_car(m, g);
        }
    }
}

/// Asks for a shared car `ahead` m in front of the player.
pub fn spawn_car(m: &Mod, client: &Client, model: u64, ahead: f32) -> Result<String, String> {
    let player = game::player_ped(m).ok_or("no player")?;
    let at = game::coords(m, player).ok_or("no position")?;
    let heading = world::heading(m, player).unwrap_or(0.0);
    let r = heading.to_radians();
    let pos = [at.x - r.sin() * ahead, at.y + r.cos() * ahead, at.z];
    client.spawn_object(larp_net::ObjectKind::Vehicle, model, pos, heading);
    Ok(format!("asked the server for a shared car ({model:x}) at ({:.1}, {:.1}, {:.1})", pos[0], pos[1], pos[2]))
}

/// Every tick while connected: makes, moves and sends the objects.
pub fn tick(m: &Mod, client: &Client, view: &View) {
    let Some(me) = view.id else { return };
    if !world::screen_faded_in(m) {
        return;
    }
    // Gone from the server: gone here.
    let gone: Vec<Local> = {
        let mut o = objects();
        let ids: Vec<u32> = o.by_id.keys().copied().filter(|id| !view.objects.contains_key(id)).collect();
        ids.iter().filter_map(|id| o.by_id.remove(id)).collect()
    };
    for l in gone {
        if let Some(g) = l.slot.guid()
            && !(l.parked && l.owner == me)
        {
            crate::puppets::retire_car(m, g);
        }
    }
    let player = game::player_ped(m);
    let start = *objects().start.get_or_insert_with(Instant::now);
    for (id, net) in &view.objects {
        // NPCs are crate::npcs' and the puppets'.
        if net.kind != larp_net::ObjectKind::Vehicle {
            continue;
        }
        let kept = objects().by_id.remove(id);
        // An empty car we shared and no longer know (answered too late): taken
        // off the list. Making it would put a second one on top of the first.
        if kept.is_none() && net.owner == me && net.tag & larp_net::PARKED_TAG != 0 && !crate::parked::awaits(net.tag) {
            client.remove_object(*id);
            continue;
        }
        let mut l = kept.unwrap_or_else(|| {
            // One we shared ourselves is already here.
            let own = (net.owner == me).then(|| crate::parked::claim(net.tag)).flatten();
            let slot = own.map_or(Slot::None, |guid| Slot::Have { guid, model: net.model });
            Local { slot, last_sent: None, asked_take: None, owner: net.owner, generation: net.generation, seq: 0, last_trace: None, peak_gap_ms: 0, published: 0, doing: "new", parked: false, steered: None, copied: Default::default() }
        });
        // Taken by a driver, it is parked no more.
        l.parked = net.tag & larp_net::PARKED_TAG != 0;
        if l.owner != net.owner || l.generation != net.generation {
            m.log(&format!("objects: {id} now #{}'s{}", net.owner, if net.owner == me { " (ours)" } else { "" }));
            l.owner = net.owner;
            l.generation = net.generation;
            l.seq = 0;
            l.asked_take = None;
            l.steered = None;
            l.last_sent = None;
            l.last_trace = None;
            l.peak_gap_ms = 0;
            l.published = 0;
            l.copied = Default::default();
        }
        // Where it is: the owner's latest state, else where the server last had it.
        let state = view.object_states.get(id).map(|(s, _)| *s);
        let (pos, heading) = state.map_or((net.pos, net.heading), |s| (s.pos, s.heading));
        let at = Vector3::new(pos[0], pos[1], pos[2]);
        // Ours that the game itself took away is gone, not to be made again.
        if net.owner == me && net.tag & larp_net::PARKED_TAG != 0 && l.slot.guid().is_some_and(|g| !world::exists(m, g)) {
            client.remove_object(*id);
            continue;
        }
        puppets::drive_slot(m, &mut l.slot, true, net.model, at, heading, None);
        let Some(veh) = l.slot.guid() else {
            l.doing = "spawning";
            objects().by_id.insert(*id, l);
            continue;
        };
        if net.owner == me {
            l.doing = "ours";
            // A parked car standing still says so once a second.
            let every = if l.parked && world::speed(m, veh) < 0.3 { Duration::from_secs(1) } else { SEND_EVERY };
            if l.last_sent.is_none_or(|t| t.elapsed() >= every)
                && let Some(c) = game::coords(m, veh)
            {
                let vel = world::velocity(m, veh);
                let mut s = PlayerState {
                    time: start.elapsed().as_millis() as u32,
                    pos: [c.x, c.y, c.z],
                    heading: world::heading(m, veh).unwrap_or(heading),
                    speed: world::speed(m, veh),
                    velocity: [vel.x, vel.y, vel.z],
                    vehicle: net.model,
                    ..PlayerState::default()
                };
                if let Some(r) = world::rotation(m, veh) {
                    (s.pitch, s.roll) = (r.x, r.y);
                }
                s.aim = crate::damage::of(m, veh);
                if player.is_some_and(|p| world::vehicle_of(m, p) == Some(veh) && world::seat_of(m, p, veh) == Some(-1)) {
                    s.aim[1] = crate::drive::read(m);
                }
                l.seq = l.seq.wrapping_add(1);
                s.seq = l.seq;
                let now = Instant::now();
                let gap = l.last_sent.map_or(0, |t| now.duration_since(t).as_millis().min(u32::MAX as u128) as u32);
                l.peak_gap_ms = l.peak_gap_ms.max(gap);
                l.published = l.published.saturating_add(1);
                if (!l.parked || s.speed >= 0.3) && l.last_trace.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(10)) {
                    let seat = player.filter(|&p| world::vehicle_of(m, p) == Some(veh)).and_then(|p| world::seat_of(m, p, veh));
                    crate::stats::vehicle_event(format!(
                        "ev=vehpub id={id} gen={} owner={me} seq={} time_ms={} n={} gap_ms={} max_gap_ms={} speed={:.2} vx={:.2} vy={:.2} vz={:.2} seat={} parked={}",
                        net.generation, s.seq, s.time, l.published, gap, l.peak_gap_ms, s.speed, vel.x, vel.y, vel.z, seat.unwrap_or(-2), u8::from(l.parked)
                    ));
                    l.last_trace = Some(now);
                    l.peak_gap_ms = 0;
                    l.published = 0;
                }
                client.send_object_state(*id, net.generation, s);
                l.last_sent = Some(now);
            }
        } else {
            if let Some(s) = &state {
                // What we did to it goes to its owner; then it is as theirs.
                if let Some(damage) = crate::damage::taken(m, veh) {
                    let at = [s.pos[0], s.pos[1], s.pos[2]];
                    let mut hit = Impact::hit(0, ImpactKind::Other, damage, 0, at);
                    hit.target = EntityRef::Object(*id);
                    client.impact(hit);
                }
                crate::damage::follow(m, veh, s);
            }
            // Someone else's: in its driver's seat, ask for it; else follow
            // its owner's states.
            let driving = player.is_some_and(|p| world::vehicle_of(m, p) == Some(veh) && world::seat_of(m, p, veh) == Some(-1));
            if driving {
                l.doing = "asked for (we drive it)";
                if l.asked_take.is_none_or(|t| t.elapsed() >= TAKE_EVERY) {
                    client.take(*id);
                    l.asked_take = Some(Instant::now());
                }
            } else if let Some(s) = state {
                if !l.parked || s.speed >= 0.3 || l.steered.is_none_or(|t| t.elapsed() >= Duration::from_millis(500)) {
                    let rtt = view.player_rtt.get(&net.owner).copied();
                    if let Some(doing) = view.object_history.get(id).and_then(|h| puppets::steer_copy(m, veh, h, rtt, &mut l.copied, *id, net.generation, net.owner)) {
                        l.doing = doing;
                        l.steered = Some(Instant::now());
                    }
                }
            } else {
                l.doing = "parked (no state yet)";
            }
        }
        objects().by_id.insert(*id, l);
    }
}

/// Another player's damage to one of our shared cars. False when it is not.
pub fn apply(m: &Mod, impact: &Impact) -> bool {
    let EntityRef::Object(id) = impact.target else { return false };
    let Some(car) = objects().by_id.get(&id).filter(|l| l.doing == "ours").and_then(|l| l.slot.guid()) else { return false };
    crate::damage::hurt(m, car, impact.damage);
    m.log(&format!("objects: {id} ({car}) took {} damage", impact.damage));
    true
}

pub fn report(view: Option<&View>) -> String {
    let Some(view) = view else { return "not connected".into() };
    let mut o = objects();
    let ours = view.objects.values().filter(|n| view.id == Some(n.owner)).count();
    let mut lines = vec![format!("{} shared objects, {ours} ours", view.objects.len())];
    for (id, n) in view.objects.iter().filter(|(_, n)| n.kind == larp_net::ObjectKind::Vehicle && view.id != Some(n.owner)) {
        let here = o.by_id.get_mut(id).map_or("not here yet".to_owned(), |l| {
            let veh = l.slot.guid().map_or("no vehicle".to_owned(), |g| g.to_string());
            format!("{veh}, {}; {}", l.doing, l.copied.report())
        });
        let whose = if view.id == Some(n.owner) { "ours".to_owned() } else { format!("#{}'s", n.owner) };
        lines.push(format!("{id}: {:?} {:x}, {whose}; {here}", n.kind, n.model));
    }
    lines.join("\n")
}
