//! Phase 2: other players as peds of this game ("puppets").
//!
//! Every remote player with a state gets a ped, spawned the way `spawn`
//! spawns (asked, then found by place and model), kept obedient, and steered
//! [`DELAY`] behind the newest state: states are played back on the sender's
//! clock ([`PlayerState::time`]), between the two around that moment, so the
//! 20 Hz states make smooth movement. On foot a puppet walks, runs or
//! sprints to where it should be (`TASK_GO_STRAIGHT_TO_COORD`, aimed ahead
//! so it keeps moving); too far off it is put there. In a vehicle the
//! puppet gets one of the same model, sits in the driver's seat, and the
//! vehicle is pushed by velocity (the driver's, plus what closes the gap):
//! vehicles are synced by their driver. A puppet vehicle stops for anyone on
//! foot in its way and is never put in place onto someone.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use larp_mod_api::{Guid, Mod, Vector3, game};
use larp_net::{PlayerState, View, flags};

use crate::world;

/// How far behind the newest state puppets play.
pub const DELAY: Duration = Duration::from_millis(100);
/// How far past the newest state a puppet goes on (when states stop coming).
const EXTRAPOLATE: f64 = 0.25;
/// Farther off than this (m) a puppet on foot is put in place.
const SNAP_ON_FOOT: f32 = 6.0;
const SNAP_IN_VEHICLE: f32 = 12.0;
/// How often a puppet's go-to is given again while it moves straight on:
/// sooner when its pace or direction changes or it falls behind. Each
/// go-to replaces the last task through a pooled record of the title's
/// (title+0x13B4260), which once faulted (an empty +28h): fewer is safer.
const RETASK: Duration = Duration::from_millis(1000);
/// A turn (degrees) that gives a moving puppet a new go-to at once.
const RETASK_TURN: f32 = 20.0;
/// How long a jumping puppet is left to its jump before it is steered again.
const JUMP_HOLD: Duration = Duration::from_millis(1100);
const SPAWN_WAIT: Duration = Duration::from_secs(5);
const FIND_RADIUS: f32 = 4.0;

/// An entity of a puppet's, from asked to there.
#[derive(Clone, Copy, Debug, Default)]
enum Slot {
    #[default]
    None,
    /// Asked for at `at`; `before` was nearest there before.
    Asked { model: u64, at: Vector3, before: Option<Guid>, since: Instant },
    Have { guid: Guid, model: u64 },
    /// Gave up (the model did not load or nothing was made); tried again after a while.
    Failed { since: Instant },
}

impl Slot {
    fn guid(self) -> Option<Guid> {
        match self {
            Slot::Have { guid, .. } => Some(guid),
            _ => None,
        }
    }
}

#[derive(Debug)]
struct Puppet {
    ped: Slot,
    vehicle: Slot,
    /// When the last go-to was given, at what pace, along what heading.
    tasked: Option<(Instant, f32, f32)>,
    health: i16,
    weapon: u64,
    seated_check: Option<Instant>,
    /// What the last steer did, for `mod sixm puppets`.
    doing: &'static str,
    /// The error (m) between the puppet and where it should be, last tick.
    error: f32,
    /// Steering since the last report: ticks, their summed and largest error, snaps.
    ticks: u32,
    error_sum: f32,
    error_max: f32,
    snaps: u32,
    /// Ticks its vehicle stood still for someone in the way, since the last report.
    yields: u32,
    /// Whether the last state had [`flags::JUMPING`]: a jump starts when it turns on.
    jumping: bool,
    /// When its last jump began: a new go-to task in the next second would
    /// cancel the jump, so on-foot steering waits that long.
    jumped_at: Option<Instant>,
    /// Jumps since the last report.
    jumps: u32,
    /// The vehicle it rides in as a passenger: another puppet's.
    riding: Option<Guid>,
}

/// A puppet's vehicle another puppet may ride in: whose, which, what model.
#[derive(Clone, Copy)]
struct Host {
    player: u32,
    vehicle: Guid,
    model: u64,
}

impl Puppet {
    fn note(&mut self, error: f32) {
        self.error = error;
        self.ticks += 1;
        self.error_sum += error;
        self.error_max = self.error_max.max(error);
    }

    fn new() -> Self {
        Puppet { ped: Slot::None, vehicle: Slot::None, tasked: None, health: 0, weapon: 0, seated_check: None, doing: "new", error: 0.0, ticks: 0, error_sum: 0.0, error_max: 0.0, snaps: 0, yields: 0, jumping: false, jumped_at: None, jumps: 0, riding: None }
    }
}

struct Puppets {
    on: bool,
    by_player: BTreeMap<u32, Puppet>,
}

static PUPPETS: Mutex<Puppets> = Mutex::new(Puppets { on: true, by_player: BTreeMap::new() });

fn puppets() -> std::sync::MutexGuard<'static, Puppets> {
    PUPPETS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether `g` is a puppet's ped or vehicle.
pub fn is_puppet(g: Guid) -> bool {
    puppets().by_player.values().any(|p| p.ped.guid() == Some(g) || p.vehicle.guid() == Some(g))
}

pub fn set_on(m: &Mod, on: bool) {
    puppets().on = on;
    if !on {
        clear(m);
    }
}

/// Deletes every puppet.
pub fn clear(m: &Mod) {
    let all: Vec<Puppet> = std::mem::take(&mut puppets().by_player).into_values().collect();
    for p in all {
        remove(m, &p);
    }
}

fn remove(m: &Mod, p: &Puppet) {
    if let Some(g) = p.ped.guid() {
        world::delete(m, g, false);
    }
    if let Some(g) = p.vehicle.guid() {
        world::delete(m, g, true);
    }
}

/// The state `player` should show now: [`DELAY`] behind, on its clock.
pub fn sample(history: &VecDeque<(PlayerState, Instant)>, now: Instant) -> Option<PlayerState> {
    let newest = history.back()?;
    // The sender's clock against ours: the least delayed state tells it best.
    let offset = history
        .iter()
        .map(|(s, at)| -(now.saturating_duration_since(*at).as_secs_f64()) - f64::from(s.time) / 1000.0)
        .fold(f64::INFINITY, f64::min);
    let t = -DELAY.as_secs_f64() - offset; // the sender's time to show
    let time = |s: &PlayerState| f64::from(s.time) / 1000.0;
    if history.len() == 1 || t <= time(&history[0].0) {
        return Some(history[0].0);
    }
    let i = history.iter().position(|(s, _)| time(s) >= t);
    let (a, b, k) = match i {
        Some(i) => {
            let (a, b) = (&history[i - 1].0, &history[i].0);
            let span = time(b) - time(a);
            (a, b, if span > 0.0 { (t - time(a)) / span } else { 1.0 })
        }
        None => {
            // Past the newest: go on along the last step, a little.
            let (a, b) = (&history[history.len() - 2].0, &newest.0);
            let span = time(b) - time(a);
            let past = (t - time(b)).min(EXTRAPOLATE);
            (a, b, if span > 0.0 { 1.0 + past / span } else { 1.0 })
        }
    };
    let k = k as f32;
    let lerp = |x: f32, y: f32| x + (y - x) * k;
    let mut s = if k < 0.5 { *a } else { *b };
    s.pos = [lerp(a.pos[0], b.pos[0]), lerp(a.pos[1], b.pos[1]), lerp(a.pos[2], b.pos[2])];
    let turn = ((b.heading - a.heading + 540.0) % 360.0) - 180.0;
    s.heading = (a.heading + turn * k.min(1.0) + 360.0) % 360.0;
    s.speed = lerp(a.speed, b.speed);
    s.velocity = [lerp(a.velocity[0], b.velocity[0]), lerp(a.velocity[1], b.velocity[1]), lerp(a.velocity[2], b.velocity[2])];
    Some(s)
}

fn v3(p: [f32; 3]) -> Vector3 {
    Vector3::new(p[0], p[1], p[2])
}

/// Spawns, steers and removes puppets to match `view`.
pub fn tick(m: &Mod, view: &View, local_model: u64) {
    // As for spawns: nothing is made while the screen is faded out.
    if !puppets().on || !world::screen_faded_in(m) {
        return;
    }
    let now = Instant::now();
    // Players gone: their puppets go.
    let gone: Vec<Puppet> = {
        let mut p = puppets();
        let ids: Vec<u32> = p.by_player.keys().copied().filter(|id| !view.players.contains_key(id)).collect();
        ids.iter().filter_map(|id| p.by_player.remove(id)).collect()
    };
    for p in &gone {
        remove(m, p);
    }
    for (id, history) in &view.history {
        if !view.players.contains_key(id) {
            continue;
        }
        let Some(s) = sample(history, now) else { continue };
        // Other puppets' vehicles: a passenger's puppet rides in its driver's.
        let hosts: Vec<Host> = puppets()
            .by_player
            .iter()
            .filter(|(other, _)| *other != id)
            .filter_map(|(other, q)| match q.vehicle {
                Slot::Have { guid, model } => Some(Host { player: *other, vehicle: guid, model }),
                _ => None,
            })
            .collect();
        let mut p = puppets().by_player.remove(id).unwrap_or_else(Puppet::new);
        let model = if s.model != 0 && world::model_valid(m, s.model) { s.model } else { local_model };
        step(m, &mut p, &s, model, &hosts);
        puppets().by_player.insert(*id, p);
    }
}

/// Moves `slot` on toward having an entity of `model` near `at`.
fn drive_slot(m: &Mod, slot: &mut Slot, vehicle: bool, model: u64, at: Vector3, heading: f32) {
    let closest = |m: &Mod, at: Vector3| if vehicle { world::closest_vehicle(m, at, FIND_RADIUS, model) } else { world::closest_ped(m, at, FIND_RADIUS) };
    match *slot {
        Slot::Have { guid, model: had } => {
            if had != model || !world::exists(m, guid) {
                if world::exists(m, guid) {
                    world::delete(m, guid, vehicle);
                }
                *slot = Slot::None;
            }
        }
        Slot::None => {
            if !world::load_model(m, model) {
                return;
            }
            // A vehicle is not made on top of someone: it waits until the
            // spot is clear.
            if vehicle && someone_at(m, at, 3.0, None) {
                return;
            }
            let before = closest(m, at);
            m.log(&format!("puppet: asking for a {} of model {model:016x} at {at}", if vehicle { "vehicle" } else { "ped" }));
            let asked = if vehicle { world::request_vehicle(m, model, at, heading) } else { world::request_ped(m, model, at, heading) };
            *slot = if asked { Slot::Asked { model, at, before, since: Instant::now() } } else { Slot::Failed { since: Instant::now() } };
        }
        Slot::Asked { model: asked_model, at: asked_at, before, since } => {
            let player = game::player_ped(m);
            let found = closest(m, asked_at).filter(|g| {
                Some(*g) != before && Some(*g) != player && !is_puppet(*g) && !crate::is_ours(*g) && world::model_of(m, *g) == Some(asked_model)
            });
            match found {
                Some(guid) => {
                    m.log(&format!("puppet: found {guid}; placing"));
                    world::set_coords(m, guid, at);
                    world::set_heading(m, guid, heading);
                    if !vehicle {
                        m.log("puppet: obedient");
                        world::make_obedient(m, guid);
                    }
                    m.log("puppet: settled");
                    *slot = Slot::Have { guid, model: asked_model };
                }
                None if since.elapsed() > SPAWN_WAIT => *slot = Slot::Failed { since: Instant::now() },
                None => {}
            }
        }
        Slot::Failed { since } => {
            if since.elapsed() > Duration::from_secs(3) {
                *slot = Slot::None;
            }
        }
    }
}

fn step(m: &Mod, p: &mut Puppet, s: &PlayerState, model: u64, hosts: &[Host]) {
    let target = v3(s.pos);
    let in_vehicle = s.flags & flags::IN_VEHICLE != 0 && s.vehicle != 0;
    drive_slot(m, &mut p.ped, false, model, target, s.heading);
    let Some(ped) = p.ped.guid() else {
        p.doing = "spawning";
        return;
    };
    if s.health != p.health && s.health > 0 {
        m.log(&format!("puppet: health {}", s.health));
        world::set_health(m, ped, i32::from(s.health));
        p.health = s.health;
    }
    if s.weapon != p.weapon {
        world::set_weapon(m, ped, s.weapon);
        p.weapon = s.weapon;
    }
    let passenger = in_vehicle && s.seat >= 0;
    if passenger
        && let Some(host) = hosts.iter().find(|h| {
            h.model == s.vehicle && game::coords(m, h.vehicle).is_some_and(|c| c.distance(target) < 8.0)
        })
    {
        // A passenger rides in the driver's puppet vehicle; its own copy
        // (if it had one before the driver's came) goes.
        if let Some(own) = p.vehicle.guid() {
            world::delete(m, own, true);
            p.vehicle = Slot::None;
        }
        let check_due = p.seated_check.is_none_or(|at| at.elapsed() > Duration::from_secs(1)) || p.riding != Some(host.vehicle);
        if check_due {
            p.seated_check = Some(Instant::now());
            if world::seat_of(m, ped, host.vehicle) != Some(s.seat) {
                world::put_in(m, ped, host.vehicle, i32::from(s.seat));
            }
        }
        p.riding = Some(host.vehicle);
        let _ = host.player;
        p.doing = "riding";
        return;
    }
    p.riding = None;
    if in_vehicle {
        // The driver, or a passenger whose driver has no puppet vehicle
        // here: it drives a copy of its own.
        drive_slot(m, &mut p.vehicle, true, s.vehicle, target, s.heading);
        let Some(veh) = p.vehicle.guid() else {
            p.doing = "vehicle spawning";
            return;
        };
        let check_due = p.seated_check.is_none_or(|at| at.elapsed() > Duration::from_secs(1));
        if check_due {
            p.seated_check = Some(Instant::now());
            if world::vehicle_of(m, ped) != Some(veh) {
                world::put_in(m, ped, veh, -1);
            }
        }
        steer_vehicle(m, p, veh, s);
        return;
    }
    if p.vehicle.guid().is_none() && game::in_any_vehicle(m, ped).unwrap_or(false) {
        // Was riding, now on foot: out where the player is.
        world::set_coords(m, ped, target);
    }
    let jump = s.flags & flags::JUMPING != 0;
    if jump && !p.jumping {
        world::jump(m, ped);
        p.jumped_at = Some(Instant::now());
        p.jumps += 1;
    }
    p.jumping = jump;
    if let Some(veh) = p.vehicle.guid() {
        // Out of the vehicle: the puppet steps out where the player is.
        world::set_coords(m, ped, target);
        world::delete(m, veh, true);
        p.vehicle = Slot::None;
        p.tasked = None;
    }
    steer_on_foot(m, p, ped, s);
}

fn steer_on_foot(m: &Mod, p: &mut Puppet, ped: Guid, s: &PlayerState) {
    let Some(at) = game::coords(m, ped) else { return };
    let target = v3(s.pos);
    let error = at.distance(target);
    p.note(error);
    if p.jumped_at.is_some_and(|at| at.elapsed() < JUMP_HOLD) && error <= SNAP_ON_FOOT {
        // In the air: a go-to now would cut the jump short. Re-task on landing.
        p.doing = "jumping";
        p.tasked = None;
        return;
    }
    if error > SNAP_ON_FOOT {
        p.snaps += 1;
        world::set_coords(m, ped, target);
        world::set_heading(m, ped, s.heading);
        p.tasked = None;
        p.doing = "put in place";
        return;
    }
    let pace = if s.flags & flags::SPRINTING != 0 {
        3.0
    } else if s.flags & flags::RUNNING != 0 {
        2.0
    } else if s.flags & flags::WALKING != 0 || s.speed > 0.3 {
        if s.speed > 5.5 { 3.0 } else if s.speed > 2.6 { 2.0 } else { 1.0 }
    } else {
        0.0
    };
    let due = |p: &Puppet, pace: f32, heading: f32| {
        p.tasked.is_none_or(|(at, was, along)| {
            let turn = (((heading - along) + 540.0) % 360.0 - 180.0).abs();
            at.elapsed() >= RETASK || was != pace || turn > RETASK_TURN || (error > 1.5 && at.elapsed() >= RETASK / 4)
        })
    };
    // With the task native gone (larp blocks a native for the run once it
    // faults) the puppet is put where it should be every tick: no walking
    // animation, but in sync.
    let place = |m: &Mod, p: &mut Puppet| {
        world::set_coords(m, ped, target);
        world::set_heading(m, ped, s.heading);
        p.doing = "placed (no go-to native)";
    };
    if pace > 0.0 {
        // Aim past where it should be, along its heading, so it does not stop between tasks.
        let r = s.heading.to_radians();
        let lead = (s.speed * 0.75).max(1.5);
        let aim = Vector3::new(target.x - r.sin() * lead, target.y + r.cos() * lead, target.z);
        p.doing = if pace >= 3.0 { "sprinting" } else if pace >= 2.0 { "running" } else { "walking" };
        if due(p, pace, s.heading) {
            if world::go_to(m, ped, aim, pace).is_none() {
                return place(m, p);
            }
            p.tasked = Some((Instant::now(), pace, s.heading));
        }
    } else if error > 0.5 {
        p.doing = "closing in";
        if due(p, -1.0, s.heading) {
            if world::go_to_facing(m, ped, target, 1.0, s.heading).is_none() {
                return place(m, p);
            }
            p.tasked = Some((Instant::now(), -1.0, s.heading));
        }
    } else {
        p.doing = "standing";
        if p.tasked.is_some_and(|(_, was, _)| was != 0.0) {
            if world::go_to_facing(m, ped, target, 1.0, s.heading).is_none() {
                return place(m, p);
            }
            p.tasked = Some((Instant::now(), 0.0, s.heading));
        }
    }
}

/// Someone on foot (not `driver`) within `radius` of `at`: the player, by
/// their own position (GET_CLOSEST_PED leaves the player out), or any
/// other ped.
fn someone_at(m: &Mod, at: Vector3, radius: f32, driver: Option<Guid>) -> bool {
    let on_foot = |g: Guid| Some(g) != driver && !game::in_any_vehicle(m, g).unwrap_or(false);
    let player = game::player_ped(m).filter(|p| on_foot(*p)).and_then(|p| game::coords(m, p));
    let near = |c: Vector3| {
        let (dx, dy, dz) = (c.x - at.x, c.y - at.y, c.z - at.z);
        dx * dx + dy * dy <= radius * radius && dz.abs() < 3.0
    };
    player.is_some_and(near) || world::closest_ped(m, at, radius).is_some_and(on_foot)
}

/// Whether someone on foot stands in the way of a vehicle at `at` about to
/// be pushed at `v`: in its lane (about 2 m either side) from its front to
/// where it gets in the next ~0.8 s. (The push, not the vehicle's velocity
/// now: that is zero while it stands for someone, and it would then be
/// pushed into them the tick after.)
fn someone_ahead(m: &Mod, v: Vector3, at: Vector3, driver: Option<Guid>) -> bool {
    let speed = (v.x * v.x + v.y * v.y).sqrt();
    if speed < 0.5 {
        return false;
    }
    let (dx, dy) = (v.x / speed, v.y / speed);
    let reach = (speed * 0.8).clamp(2.0, 12.0);
    // From just past the bonnet to the reach, a point every ~2 m.
    let steps = (reach / 2.0).ceil() as i32;
    (0..=steps).any(|i| {
        let d = 3.5 + reach * i as f32 / steps as f32;
        someone_at(m, Vector3::new(at.x + dx * d, at.y + dy * d, at.z), 2.0, driver)
    })
}

fn steer_vehicle(m: &Mod, p: &mut Puppet, veh: Guid, s: &PlayerState) {
    let Some(at) = game::coords(m, veh) else { return };
    let target = v3(s.pos);
    let error = at.distance(target);
    p.note(error);
    let driver = p.ped.guid();
    // A puppet car is pushed along the sender's path whatever is in it: it
    // stops for anyone on foot in its way (the player, a spawn, anyone),
    // and is not put in place onto someone.
    // The driver's velocity, plus what closes the gap in about half a second.
    let gain = 2.0;
    let v = Vector3::new(
        s.velocity[0] + (target.x - at.x) * gain,
        s.velocity[1] + (target.y - at.y) * gain,
        s.velocity[2] + (target.z - at.z) * gain,
    );
    let why = if someone_ahead(m, v, at, driver) {
        Some("stopped for someone ahead")
    } else if error > SNAP_IN_VEHICLE && someone_at(m, target, 3.0, driver) {
        Some("waiting: someone where it should be")
    } else {
        None
    };
    if let Some(why) = why {
        if p.yields == 0 {
            m.log(&format!("puppet: vehicle {why}"));
        }
        p.yields += 1;
        world::set_velocity(m, veh, Vector3::new(0.0, 0.0, 0.0));
        p.doing = why;
        return;
    }
    if error > SNAP_IN_VEHICLE {
        p.snaps += 1;
        world::set_coords(m, veh, target);
        world::set_heading(m, veh, s.heading);
        p.doing = "vehicle put in place";
        return;
    }
    world::set_velocity(m, veh, v);
    // Heading eased halfway each tick. Pitch and roll are left to the
    // vehicle's own physics on the ground, and set only when far off the
    // sender's (a jump, a roll-over): the whole rotation is put then.
    let wrap = |d: f32| ((d + 540.0) % 360.0) - 180.0;
    match world::rotation(m, veh) {
        Some(r) if wrap(s.pitch - r.x).abs() > 15.0 || wrap(s.roll - r.y).abs() > 15.0 => {
            world::set_rotation(m, veh, Vector3::new(s.pitch, s.roll, s.heading));
        }
        _ => {
            if let Some(h) = world::heading(m, veh) {
                let turn = wrap(s.heading - h);
                if turn.abs() > 2.0 {
                    world::set_heading(m, veh, (h + turn * 0.5 + 360.0) % 360.0);
                }
            }
        }
    }
    p.doing = "driving";
}

/// One line per puppet, for `mod sixm puppets`.
pub fn report(view: &View) -> String {
    let mut p = puppets();
    let mut lines = vec![format!("puppets {} ({} players with a state)", if p.on { "on" } else { "off" }, view.history.len())];
    for (id, q) in p.by_player.iter_mut() {
        let name = view.players.get(id).map_or("?", |i| i.name.as_str());
        let ped = q.ped.guid().map_or(format!("{:?}", q.ped).chars().take(40).collect(), |g| g.to_string());
        let veh = q.vehicle.guid().map(|g| format!(" vehicle {g}")).unwrap_or_default();
        let mean = if q.ticks > 0 { q.error_sum / q.ticks as f32 } else { 0.0 };
        lines.push(format!(
            "#{id} {name}: ped {ped}{veh}; {} {:.2} m off; since the last report {} ticks, error mean {mean:.2} max {:.2} m, {} put in place, {} stopped for someone, {} jumps",
            q.doing, q.error, q.ticks, q.error_max, q.snaps, q.yields, q.jumps
        ));
        (q.ticks, q.error_sum, q.error_max, q.snaps, q.yields, q.jumps) = (0, 0.0, 0.0, 0, 0, 0);
    }
    lines.join("\n")
}
