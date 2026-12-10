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
const SPAWN_NOTICE: Duration = Duration::from_secs(8);

// A tight center test avoids blocking normal adjacent parking spaces.
fn spawn_overlap(a: Vector3, b: Vector3) -> bool {
    (a.x - b.x).hypot(a.y - b.y) <= 1.8 && (a.z - b.z).abs() <= 1.5
}

fn manual(n: &larp_net::NetObject) -> bool {
    n.kind == larp_net::ObjectKind::Vehicle && n.tag == 0
}

fn ordered_vehicles(objects: &BTreeMap<u32, larp_net::NetObject>) -> impl Iterator<Item = (&u32, &larp_net::NetObject)> {
    // Parked cars and owner-driven replicas can share the same native
    // creation throttle. Give explicit spawn requests first use of it.
    objects.iter().filter(|(_, n)| manual(n)).chain(objects.iter().filter(|(_, n)| {
        n.kind == larp_net::ObjectKind::Vehicle && !manual(n)
    }))
}

fn spawn_event(m: &Mod, id: u32, mine: bool, phase: u8, model: u64) {
    let event = match phase { 0 => "received", 1 => "ready", 2 => "waiting", 4 => "blocked", _ => "unconfirmed" };
    let data = format!("ev=carspawn_{event} id={id} own={} model={model:016x}", u8::from(mine));
    m.log(&data);
    crate::stats::event(data);
}

struct Local {
    slot: Slot,
    last_sent: Option<Instant>,
    asked_take: Option<Instant>,
    /// Whose it was last tick, to log a change of hands.
    owner: u32,
    doing: &'static str,
    /// A parked car (`crate::parked`): ours stays when the object goes.
    parked: bool,
    steered: Option<Instant>,
    /// For steering another's (see [`puppets::steer_copy`]).
    copied: puppets::Copied,
    received: Instant,
    waited: bool,
    unconfirmed: bool,
    bound: bool,
    // A blocked spawn retries without scanning every frame.
    blocked_until: Option<Instant>,
    next_paint_read: Instant,
    paint_playback: crate::vehicle_paint::Playback,
}

struct Objects {
    by_id: BTreeMap<u32, Local>,
    seq: u32,
    start: Option<Instant>,
}

static OBJECTS: Mutex<Objects> = Mutex::new(Objects { by_id: BTreeMap::new(), seq: 0, start: None });

fn objects() -> std::sync::MutexGuard<'static, Objects> {
    OBJECTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether `g` is a shared object's vehicle here.
pub fn is_object(g: Guid) -> bool {
    objects().by_id.values().any(|l| l.slot.guid() == Some(g))
}

/// A bound shared car by exact server object ID, never by proximity or model alone.
pub fn paint_vehicle(view: &View, id: u32) -> Option<(Guid, u64)> {
    let n = view.objects.get(&id)?;
    if n.kind != larp_net::ObjectKind::Vehicle { return None; }
    let local = objects();
    let l = local.by_id.get(&id)?;
    if !l.bound { return None; }
    Some((l.slot.guid()?, n.model))
}

/// Shared objects' vehicles here with their owners and models, for puppets
/// to sit in.
pub fn vehicles(view: &View) -> Vec<(u32, Guid, u64)> {
    let o = objects();
    view.objects.values().filter_map(|n| o.by_id.get(&n.id).and_then(|l| l.slot.guid()).map(|g| (n.owner, g, n.model))).collect()
}

/// One lookup per snapshot, not one sweep of all shared cars per puppet. p11
/// has no exact player->vehicle ID: use this only to defer a redundant create,
/// never to attach a ped or transfer authority. Parked cars are not evidence.
pub fn unbound_cars(view: &View) -> BTreeMap<u32, Vec<(u64, Vector3)>> {
    let local=objects();
    let mut out=BTreeMap::<u32,Vec<(u64,Vector3)>>::new();
    for n in view.objects.values().filter(|n| n.kind==larp_net::ObjectKind::Vehicle && n.tag & larp_net::PARKED_TAG==0) {
        if local.by_id.get(&n.id).and_then(|l|l.slot.guid()).is_some(){continue}
        let pos=view.object_states.get(&n.id).map_or(n.pos,|(s,_)|s.pos);
        out.entry(n.owner).or_default().push((n.model,Vector3::new(pos[0],pos[1],pos[2])));
    }
    out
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
    for (id, net) in ordered_vehicles(&view.objects) {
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
            if manual(net) { spawn_event(m, *id, net.owner == me, 0, net.model); }
            Local { slot, last_sent: None, asked_take: None, owner: net.owner, doing: "new", parked: false, steered: None, copied: Default::default(),
                received: Instant::now(), waited: false, unconfirmed: false, bound: false, blocked_until: None, next_paint_read: Instant::now(), paint_playback: Default::default() }
        });
        // Taken by a driver, it is parked no more.
        l.parked = net.tag & larp_net::PARKED_TAG != 0;
        if l.owner != net.owner {
            m.log(&format!("objects: {id} now #{}'s{}", net.owner, if net.owner == me { " (ours)" } else { "" }));
            l.owner = net.owner;
            l.copied = Default::default();
        }
        // Where it is: the owner's latest state, else where the server last had it.
        let state = view.object_states.get(id).map(|(s, _)| *s);
        let (pos, heading) = state.map_or((net.pos, net.heading), |s| (s.pos, s.heading));
        let at = Vector3::new(pos[0], pos[1], pos[2]);
        // Ours that the game itself took away is gone, not to be made again.
        if net.owner == me && net.tag & larp_net::PARKED_TAG != 0 && l.slot.guid().is_some_and(|g| world::existence(m, g)==Some(false)) {
            client.remove_object(*id);
            continue;
        }
        // Do not put a new network car inside an existing native car. A
        // pre-existing vehicle is not proof of network identity: never bind,
        // delete, or relocate it here. Bound and outstanding requests must
        // continue normally, even with a car at the request position.
        if matches!(l.slot, Slot::None) {
            let now = Instant::now();
            let waiting = l.blocked_until.is_some_and(|until| now < until);
            if waiting || world::closest_vehicle(m, at, 2.5, 0).is_some_and(|g| {
                game::coords(m, g).is_some_and(|c| spawn_overlap(c, at))
            }) {
                if !waiting { l.blocked_until = Some(now + Duration::from_millis(350)); }
                l.doing = "waiting for occupied spawn position";
                if manual(net) && !l.waited && l.received.elapsed() >= SPAWN_NOTICE {
                    spawn_event(m, *id, net.owner == me, 4, net.model);
                    l.waited = true;
                }
                objects().by_id.insert(*id, l);
                continue;
            }
            l.blocked_until = None;
        }
        let key = if manual(net) { puppets::VehicleKey::Manual(*id) } else { puppets::VehicleKey::Shared(*id) };
        puppets::drive_slot(m, &mut l.slot, Some(key), net.model, at, heading, None);
        let Some(veh) = l.slot.guid() else {
            let held = matches!(l.slot, Slot::HeldVehicle { .. });
            l.doing = if held { "creation could not be confirmed" } else { "waiting for local creation" };
            if manual(net) && !l.bound && ((held && !l.unconfirmed)
                || (!held && !l.waited && l.received.elapsed() >= SPAWN_NOTICE)) {
                spawn_event(m, *id, net.owner == me, if held { 3 } else { 2 }, net.model);
                if net.owner == me {
                    m.notify(if held { "SixM: car creation could not be confirmed. Try a different model." }
                        else { "SixM: the server accepted your car. Waiting for it to appear locally." }, 5400);
                }
                if held { l.unconfirmed = true; } else { l.waited = true; }
            }
            objects().by_id.insert(*id, l);
            continue;
        };
        if manual(net) && !l.bound {
            spawn_event(m, *id, net.owner == me, 1, net.model);
            if net.owner == me { m.notify("SixM: your car is ready.", 3000); }
            l.bound = true;
        }
        if net.owner == me {
            l.doing = "ours";
            // Capture on initial ownership only for now. Do not overwrite the
            // retained owner appearance with a newly generated local copy.
            let now = Instant::now();
            if let Some(epoch) = net.paint_epoch
                && net.paint.is_none() && l.bound && now >= l.next_paint_read
            {
                l.next_paint_read = now + Duration::from_secs(3);
                if let Some(paint) = crate::vehicle_paint::capture(m, veh, net.model) {
                    client.vehicle_paint(*id, epoch, net.model, paint);
                }
            }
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
                let mut o = objects();
                o.seq = o.seq.wrapping_add(1);
                s.seq = o.seq;
                drop(o);
                client.send_object_state(*id, s);
                l.last_sent = Some(Instant::now());
            }
        } else {
            if manual(net) && let Some(paint) = net.paint {
                l.paint_playback.apply(m, veh, net.model, paint);
            }
            if let Some(s) = &state {
                // What we did to it goes to its owner; then it is as theirs.
                if let Some(damage) = crate::damage::taken(m, veh) {
                    let at = [s.pos[0], s.pos[1], s.pos[2]];
                    let mut hit = Impact::hit(0, ImpactKind::Other, damage, 0, at);
                    hit.target = EntityRef::Object(*id);
                    client.impact(hit);
                }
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
                    if let Some(doing) = view.object_history.get(id).and_then(|h| puppets::steer_copy(m, veh, h, rtt, &mut l.copied)) {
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
    for (id, n) in ordered_vehicles(&view.objects).filter(|(_, n)| manual(n) || view.id != Some(n.owner)) {
        let here = o.by_id.get_mut(id).map_or("not here yet".to_owned(), |l| {
            let veh = l.slot.guid().map_or("no vehicle".to_owned(), |g| g.to_string());
            format!("{veh}, {}; {}", l.doing, l.copied.report())
        });
        let whose = if view.id == Some(n.owner) { "ours".to_owned() } else { format!("#{}'s", n.owner) };
        lines.push(format!("{id}: {:?} {:x}, {whose}; {here}", n.kind, n.model));
    }
    lines.join("\n")
}


#[cfg(test)]
mod spawn_tests {
    use super::*;
    use larp_net::{NetObject, ObjectKind, PARKED_TAG};

    #[test]
    fn refuses_overlapping_centers_not_adjacent_spaces_or_decks() {
        let at = Vector3::new(12.0, 15.0, 3.0);
        assert!(spawn_overlap(at, at));
        assert!(spawn_overlap(at, Vector3::new(13.0, 16.0, 3.3)));
        assert!(!spawn_overlap(at, Vector3::new(14.5, 15.0, 3.0)));
        assert!(!spawn_overlap(at, Vector3::new(12.0, 15.0, 6.0)));
    }

    #[test]
    fn manual_vehicles_run_before_parked_traffic() {
        let entry = |id, kind, tag| NetObject { id, kind, tag, owner: 1, model: 123,
            pos: [0.0; 3], heading: 0.0, paint_epoch: None, paint: None };
        let objects = BTreeMap::from([
            (1, entry(1, ObjectKind::Vehicle, PARKED_TAG | 1)),
            (2, entry(2, ObjectKind::Ped, 0)),
            (3, entry(3, ObjectKind::Vehicle, 0)),
            (4, entry(4, ObjectKind::Vehicle, 0)),
            (5, entry(5, ObjectKind::Vehicle, PARKED_TAG | 2)),
        ]);
        assert_eq!(ordered_vehicles(&objects).map(|(id, _)| *id).collect::<Vec<_>>(), [3, 4, 1, 5]);
    }
}
