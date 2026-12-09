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
//!
//! Phase 3: a puppet has its player's health, so the game fights it as it
//! would anyone; what the player takes off it is a hit on its player, which
//! [`tick`] returns, and it is put back to its player's health. A puppet dies when its player's state
//! says [`flags::DEAD`] and is made again when it stops saying so. A player
//! driving a shared object ([`crate::objects`]) sits in that object's
//! vehicle here instead of a puppet vehicle of its own.
//!
//! Replication (`REPLICATION.md`): the game decides every hit on a puppet
//! (who, with what weapon, on what bone); [`tick`] passes each on as an
//! [`Impact`] for the puppet's player, whose game applies it through the same
//! path (`APPLY_DAMAGE_TO_PED` with that weapon, bone and our puppet as the
//! source, which queues the game's own damage event, so the game plays its
//! own reaction). The puppet's local reaction plays for [`IMPACT_HOLD`] (not
//! steered); it is not steered either while its player's state says
//! [`flags::RAGDOLL`].
//!
//! Phase C: clones of shared NPCs ([`larp_net::ObjectKind::Ped`] objects of
//! another game's, see [`crate::npcs`]) are puppets too, by object id
//! ([`tick_npcs`]): steered along their owner's states, fought as anyone,
//! their hits passed on as impacts on the object.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use larp_mod_api::{Guid, Mod, Vector3, game};
use larp_net::{EntityRef, Impact, ImpactKind, ObjectKind, PlayerState, View, flags};

use crate::world;

/// How far behind the newest state puppets play.
pub const DELAY: Duration = Duration::from_millis(100);
/// How far past the newest state a puppet goes on (when states stop coming).
const EXTRAPOLATE: f64 = 0.4;
/// A player not heard from this long is not shown: the server sends only the
/// players nearby, and the last place heard is not where they are.
const STALE: Duration = Duration::from_secs(3);
/// Nor one farther off than this (m): the game has nothing loaded there.
const SHOWN: f32 = 450.0;
/// The most network delay made up for by showing a player ahead of what has
/// arrived: past this, guessing errs more than lagging does.
const LEAD_MOST: Duration = Duration::from_millis(300);
/// Farther off than this (m) a puppet on foot is put in place.
const SNAP_ON_FOOT: f32 = 6.0;
const SNAP_IN_VEHICLE: f32 = 12.0;
/// ...plus this much for each m/s of the car's speed: a fast car's state is farther off without anything wrong (MTA's warp distance grows with speed the same way).
const SNAP_PER_SPEED: f32 = 0.25;
/// A moving car's heading is written only when it is off by more than this (degrees).
const HEADING_DEAD_BAND: f32 = 4.6;
/// How often a puppet's go-to is given again while it moves straight on:
/// sooner when its pace or direction changes or it falls behind. Each
/// go-to replaces the last task through a pooled record of the title's
/// (title+0x13B4260), which once faulted (an empty +28h): fewer is safer.
const RETASK: Duration = Duration::from_millis(1000);
/// A turn (degrees) that gives a moving puppet a new go-to at once.
const RETASK_TURN: f32 = 20.0;
/// How near (m) a vehicle must be to the player's place for their puppet to
/// get in, and how far it may drift once in (or when it is theirs).
const RIDE_NEAR: f32 = 8.0;
const RIDE_KEPT: f32 = 40.0;
/// How long a puppet's ped that died here lies before a new one stands in.
const REMADE_AFTER: Duration = Duration::from_secs(3);
/// How long a passenger is given to get in by the door.
const BOARD_FOR: Duration = Duration::from_secs(8);
/// An aiming puppet is given its task again when the point aimed at has
/// moved this far (m), no sooner than [`AIM_EVERY`] after the last.
const AIM_MOVED: f32 = 1.5;
const AIM_EVERY: Duration = Duration::from_millis(250);
/// And again after this long regardless: one given before the weapon was in
/// its hand raises nothing.
const AIM_AGAIN: Duration = Duration::from_secs(2);
/// How long a jumping puppet is left to its jump before it is steered again.
const JUMP_HOLD: Duration = Duration::from_millis(1100);
/// How long a swing its player threw is left to play before the steering
/// tasks the puppet again.
const SWING_HOLD: Duration = Duration::from_millis(1200);
/// How long a swing waits to be thrown: the title's task helper sometimes
/// finds the ped unable to take a task just then (a refused `TASK_MELEE`,
/// title+0x13B42CF, about 1 swing in 12); it is tried again each tick.
const SWING_WAIT: Duration = Duration::from_millis(600);
/// The least time between two clears of a fight the game started itself.
const FIGHT_CLEAR_EVERY: Duration = Duration::from_millis(500);
const SPAWN_WAIT: Duration = Duration::from_secs(5);
/// How long a new puppet ped stands before its first task.
const FRESH: Duration = Duration::from_millis(1000);
const FIND_RADIUS: f32 = 4.0;
/// How long a puppet's own reaction to an impact plays before it is steered again.
const IMPACT_HOLD: Duration = Duration::from_millis(1200);
/// Within this (m) of our player a puppet reacts to events (to being hit:
/// the game's own reaction); farther, it ignores them, so the game's AI
/// does not take it over (fleeing, cowering).
const REACT_RANGE: f32 = 8.0;
/// Farther than this (m) from a puppet, damage we did it was a shot.
const MELEE_RANGE: f32 = 6.0;
/// The least time between two shots shown for a puppet that is firing.
const SHOT_EVERY: Duration = Duration::from_millis(150);
/// The least time between two tries at giving a puppet its weapon.
const ARM_EVERY: Duration = Duration::from_secs(1);
/// How long one crouch task lasts; given again while its player stays down.
const DUCK_FOR: Duration = Duration::from_millis(2000);

/// How far (m) from where it was asked a new car may turn up.
const MADE_WITHIN: f32 = 8.0;

/// A car asked for and not found yet: where, which, since when, and every
/// vehicle there was before.
struct Awaited {
    model: u64,
    at: Vector3,
    since: Instant,
    before: std::collections::HashSet<(u64, u64)>,
}

static AWAITED: std::sync::Mutex<Vec<Awaited>> = std::sync::Mutex::new(Vec::new());

fn awaited() -> std::sync::MutexGuard<'static, Vec<Awaited>> {
    let mut a = AWAITED.lock().unwrap_or_else(|e| e.into_inner());
    a.retain(|w| w.since.elapsed() < SPAWN_WAIT * 2);
    a
}

/// Whether a car of `model` at `at` may be one we asked for and have yet to
/// find: not the game's own to share or clear.
pub fn on_its_way(model: u64, at: Vector3) -> bool {
    awaited().iter().any(|w| w.model == model && w.at.distance(at) < MADE_WITHIN)
}

/// The car made for the request at `at`: of every vehicle there is (the
/// game's search by place leaves many out), a new one of the model, nearest.
fn made_car(m: &Mod, model: u64, at: Vector3) -> Option<Guid> {
    let all = crate::pool::vehicles()?;
    let new: Vec<Guid> = {
        let waits = awaited();
        let w = waits.iter().find(|w| w.model == model && w.at.distance(at) < 0.1)?;
        all.into_iter().filter(|g| !w.before.contains(&(g.low, g.high))).collect()
    };
    new.into_iter()
        .filter(|&g| !is_puppet(g) && !crate::objects::is_object(g) && !crate::is_ours(g) && world::model_of(m, g) == Some(model))
        .filter_map(|g| game::coords(m, g).map(|c| (c.distance(at), g)))
        .filter(|(far, _)| *far < MADE_WITHIN)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, g)| g)
}

/// An entity of a puppet's, from asked to there.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) enum Slot {
    #[default]
    None,
    /// Asked for at `at`; `before` was nearest there before.
    Asked { model: u64, at: Vector3, before: Option<Guid>, since: Instant },
    Have { guid: Guid, model: u64 },
    /// Gave up (the model did not load or nothing was made); tried again after a while.
    Failed { since: Instant },
}

impl Slot {
    pub(crate) fn guid(self) -> Option<Guid> {
        match self {
            Slot::Have { guid, .. } => Some(guid),
            _ => None,
        }
    }
}

#[derive(Debug)]
struct Puppet {
    ped: Slot,
    window: crate::stats::Window,
    /// For its car's front wheels (see [`wheel_angle`]).
    steering: Option<(f32, Instant, f32)>,
    physics_tick: Option<Instant>,
    last_write: Option<(Vector3,Vector3)>,
    snapshot_age: Duration,
    /// Its player's clock against ours, steadied (see [`steady`]).
    clock: Option<f64>,
    /// How much its car shakes: its velocity last tick, and the changes in it
    /// since the last report, flat and vertical (sum, sum, count).
    shake: (Option<Vector3>, f32, f32, u32),
    /// In the relationship group the player likes (it is in a vehicle).
    liked: bool,
    /// The car it is getting into by the door, and since when.
    boarding: Option<(Guid, Instant)>,
    /// What its player wears, and what it was dressed in.
    look: Vec<u32>,
    dressed: crate::outfit::Dressed,
    vehicle: Slot,
    /// When the last go-to was given, at what pace, along what heading.
    tasked: Option<(Instant, f32, f32)>,
    health: i16,
    weapon: u64,
    /// When its weapon was last asked for.
    armed_at: Option<Instant>,
    seated_check: Option<Instant>,
    /// The doors last set on its vehicle.
    doors: u8,
    /// The engine state last set on its vehicle.
    engine: Option<bool>,
    /// What the last steer did, for `mod sixm puppets`.
    doing: &'static str,
    /// The error (m) between the puppet and where it should be, last tick.
    error: f32,
    /// Steering since the last report: ticks, their summed and largest error, snaps.
    ticks: u32,
    error_sum: f32,
    error_max: f32,
    snaps: u32,
    /// Ticks in a row the car sat lower than its driver's with no climb: forced up after two.
    force_z: u8,
    /// Where the car was last read when that changed, since when it has not moved, and when it was last freed.
    last_at: Option<Vector3>,
    /// When the car's place last read differently.
    fresh_time: Option<Instant>,
    /// A passenger's copy out of its seat (or with no car) since when, and when this last said so.
    seat_miss: Option<Instant>,
    seat_said: Option<Instant>,
    /// On foot: the target's last height, and since when the ped has sat below it.
    prev_target_z: Option<f32>,
    sunk_since: Option<Instant>,
    /// The last round trip to this player, for what is reported.
    last_rtt_ms: f32,
    still_since: Option<Instant>,
    freed_at: Option<Instant>,
    /// Ticks its vehicle stood still for someone in the way, since the last report.
    yields: u32,
    /// Whether the last state had [`flags::JUMPING`]: a jump starts when it turns on.
    jumping: bool,
    /// When its last jump began: a new go-to task in the next second would
    /// cancel the jump, so on-foot steering waits that long.
    jumped_at: Option<Instant>,
    /// Jumps since the last report.
    jumps: u32,
    /// The aiming task it has: when it was given, at what point, what pace.
    aiming: Option<(Instant, Vector3, f32)>,
    /// When its last shot was shown, and its last crouch task given.
    shot_at: Option<Instant>,
    /// Since when its ped has lain dead while its player lives.
    died_at: Option<Instant>,
    ducked_at: Option<Instant>,
    /// The vehicle it rides in as a passenger: another puppet's.
    riding: Option<Guid>,
    /// Whether its health was raised to the buffer; whether it was killed
    /// for its player's death; health the player took off it, not yet sent.
    /// The health it was topped up to (the game caps what can be set, so
    /// this is read back, not assumed); None until topped up.
    base: Option<i32>,
    dead: bool,
    /// The ped last steered and since when it was there: a ped is left a
    /// moment ([`FRESH`]) before its first task.
    ped_since: Option<(Guid, Instant)>,
    /// Ticks a task was held back because the ped could not take one.
    held: u32,
    /// Fights of its own the game started that were cleared.
    fights_stopped: u32,
    /// When its player last swung (the replayed attack is playing), and
    /// when a fight of its own was last cleared.
    swung_at: Option<Instant>,
    /// A swing to throw at the next ticks: its target, when it came, tries.
    swing_queued: Option<(Guid, Instant, u32)>,
    /// Swings thrown only on a later try, and swings given up.
    swing_retried: u32,
    swing_dropped: u32,
    fight_cleared_at: Option<Instant>,
    swings: u32,
    hurt: i32,
    /// Whether our vehicle did the damage in `hurt`.
    hurt_by_vehicle: bool,
    /// When we last struck it: its reaction plays until IMPACT_HOLD after.
    struck_at: Option<Instant>,
    /// The impact we gave it this tick, for its player.
    impact: Option<Impact>,
    /// Impacts given since it came.
    impacts: u32,
    /// Whether it reacts to events now (near our player).
    events_open: bool,
}

/// A puppet's vehicle another puppet may ride in: whose, which, what model.
#[derive(Clone, Copy)]
struct Host {
    player: u32,
    vehicle: Guid,
    model: u64,
    /// A shared object's vehicle (its owner drives it), not a puppet's.
    shared: bool,
    id: u32,
}

impl Puppet {
    fn note(&mut self, error: f32) {
        self.error = error;
        self.ticks += 1;
        self.error_sum += error;
        self.error_max = self.error_max.max(error);
    }

    fn new() -> Self {
        Puppet { ped: Slot::None, look: Vec::new(), dressed: Default::default(), vehicle: Slot::None, tasked: None, health: 0, weapon: 0, armed_at: None, seated_check: None, doors: 0, engine: None, doing: "new", error: 0.0, ticks: 0, error_sum: 0.0, error_max: 0.0, snaps: 0, force_z: 0, last_at: None, fresh_time: None, seat_miss: None, seat_said: None, prev_target_z: None, sunk_since: None, last_rtt_ms: 0.0, still_since: None, freed_at: None, yields: 0, jumping: false, jumped_at: None, jumps: 0, shot_at: None, died_at: None, ducked_at: None, riding: None, base: None, dead: false, hurt: 0, ped_since: None, held: 0, fights_stopped: 0, swung_at: None, swing_queued: None, swing_retried: 0, swing_dropped: 0, fight_cleared_at: None, swings: 0, hurt_by_vehicle: false, struck_at: None, impact: None, impacts: 0, events_open: false, aiming: None, boarding: None, liked: false, shake: (None, 0.0, 0.0, 0), clock: None, steering: None, physics_tick: None, last_write: None, snapshot_age: Duration::ZERO, window: Default::default() }
    }
}

struct Puppets {
    on: bool,
    by_player: BTreeMap<u32, Puppet>,
    /// Clones of other games' NPCs, by object id.
    by_object: BTreeMap<u32, Puppet>,
}

static PUPPETS: Mutex<Puppets> = Mutex::new(Puppets { on: true, by_player: BTreeMap::new(), by_object: BTreeMap::new() });

fn puppets() -> std::sync::MutexGuard<'static, Puppets> {
    PUPPETS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Player `player`'s puppet ped here.
pub fn ped_of(player: u32) -> Option<Guid> {
    puppets().by_player.get(&player).and_then(|p| p.ped.guid())
}

/// What is kept from tick to tick for a copy of someone's vehicle (a shared
/// object's): its owner's clock, its wheels, doors and engine.
pub(crate) struct Copied(Puppet, CopyWindow);
#[derive(Default)]
struct CopyWindow {
    since: Option<Instant>, frames: u32, snaps: u32, frees: u32, stale: u32, predicted: u32, capped: u32,
    max_error: f32, last_write: Option<(Vector3, Vector3)>,
}

impl Default for Copied {
    fn default() -> Self {
        Self(Puppet::new(), CopyWindow::default())
    }
}

impl Copied {
    /// How it has followed since the last asking, in words.
    pub(crate) fn report(&mut self) -> String {
        let p = &mut self.0;
        let n = std::mem::take(&mut p.ticks);
        let mean = std::mem::take(&mut p.error_sum) / n.max(1) as f32;
        let (_, flat, up, k) = std::mem::replace(&mut p.shake, (None, 0.0, 0.0, 0));
        let k = k.max(1) as f32;
        let max = std::mem::take(&mut p.error_max);
        format!("{n} ticks, off {mean:.2} max {max:.2} m, shake {:.2}/{:.2}, {} put in place", flat / k, up / k, std::mem::take(&mut p.snaps))
    }
}

/// Pushes a copy of someone's vehicle along its owner's states the way a
/// puppet's is pushed: played back on the owner's clock and carried on over
/// the network's delay (`rtt` to the owner). What it did, in words.
pub(crate) fn steer_copy(m: &Mod, veh: Guid, history: &VecDeque<(PlayerState, Instant)>, rtt: Option<Duration>, kept: &mut Copied, id: u32, generation: u64, owner: u32) -> Option<&'static str> {
    let now = Instant::now();
    kept.0.snapshot_age = now.saturating_duration_since(history.back()?.1);
    let history = one_sender(history);
    let trim = steady(&mut kept.0.clock, &history, now);
    let offset = offset_of(&history, now) + trim;
    let t = lead(rtt, true).as_secs_f64() - DELAY.as_secs_f64() - offset;
    let s = sample_on_clock(&history, t)?;
    kept.0.last_rtt_ms = rtt.map_or(0.0, |r| r.as_secs_f32()*1000.0);
    let since = *kept.1.since.get_or_insert(now);
    kept.0.last_write = None;
    steer_vehicle(m, &mut kept.0, veh, &s);
    let p = &kept.0;
    let w = &mut kept.1;
    if let Some(pair) = p.last_write { w.last_write = Some(pair); }
    w.frames += 1;
    w.snaps += u32::from(p.doing == "vehicle put in place");
    w.frees += u32::from(p.doing == "vehicle freed");
    w.stale += u32::from(p.doing == "stale: local physics");
    w.max_error = w.max_error.max(p.error);
    // sample_at forecasts on the sender clock, not from raw arrival age.
    let (last,_) = history.back()?;
    let past = t-f64::from(last.time)/1000.0;
    w.predicted += u32::from(past>0.0);
    w.capped += u32::from(past>EXTRAPOLATE);
    if now.duration_since(since).as_secs() >= 10 {
        if s.speed >= 0.3 || w.snaps+w.frees+w.stale > 0 || w.max_error >= 1.0 {
            let zero = Vector3::new(0.0,0.0,0.0);
            let (a,b) = w.last_write.unwrap_or((zero,zero));
            crate::stats::vehicle_event(format!(
                "ev=vehwin id={id} gen={generation} owner={owner} seq={} age_ms={} src_ms={} frames={} snap={} free={} stale={} pred={} cap={} err_m={:.1} contact=unknown write={} vx={:.1} vy={:.1} vz={:.1} cmdx={:.1} cmdy={:.1} cmdz={:.1}",
                last.seq,p.snapshot_age.as_millis(),last.time,w.frames,w.snaps,w.frees,w.stale,w.predicted,w.capped,w.max_error,
                u8::from(w.last_write.is_some()),a.x,a.y,a.z,b.x,b.y,b.z));
        }
        *w = CopyWindow { since: Some(now), ..Default::default() };
    }
    Some(p.doing)
}

/// The newest run of states on one clock: after a vehicle changes hands the
/// older ones are on the last owner's, which says nothing about this one's.
fn one_sender(history: &VecDeque<(PlayerState, Instant)>) -> VecDeque<(PlayerState, Instant)> {
    let clock = |(s, at): &(PlayerState, Instant), newest: Instant| f64::from(s.time) / 1000.0 + newest.saturating_duration_since(*at).as_secs_f64();
    let Some(last) = history.back() else { return VecDeque::new() };
    let mut from = history.len() - 1;
    while from > 0 {
        let (a, b) = (&history[from - 1], &history[from]);
        if a.0.time >= b.0.time || (clock(a, last.1) - clock(last, last.1)).abs() > 2.0 {
            break;
        }
        from -= 1;
    }
    history.iter().skip(from).copied().collect()
}

/// The player whose puppet `ped` is.
pub fn player_of(ped: Guid) -> Option<u32> {
    puppets().by_player.iter().find(|(_, p)| p.ped.guid() == Some(ped)).map(|(id, _)| *id)
}

/// Player `player` swung (at `target`, a ped here): their puppet plays the
/// attack. Its damage here is nothing (the AI's melee damage is off while
/// connected); the hit, if it lands in their game, comes as a hit event.
pub fn swing(m: &Mod, player: u32, target: Option<Guid>) -> Result<(), String> {
    let ped = ped_of(player).ok_or("no puppet")?;
    if !world::can_take_task(m, ped) {
        return Err("the puppet can't take a task now".into());
    }
    // No target: at whoever is in front of it within reach, else nothing.
    let target = target.ok_or("no target")?;
    if world::melee(m, ped, target).is_some() {
        if let Some(p) = puppets().by_player.get_mut(&player) {
            swung(p);
        }
        return Ok(());
    }
    // Refused just now: the puppet's ticks try again for a moment.
    let mut all = puppets();
    let p = all.by_player.get_mut(&player).ok_or("no puppet")?;
    p.swing_queued = Some((target, Instant::now(), 1));
    Err("TASK_MELEE refused; trying again".into())
}

fn swung(p: &mut Puppet) {
    p.swung_at = Some(Instant::now());
    p.swing_queued = None;
    p.tasked = None;
    p.swings += 1;
    p.doing = "swinging";
}

/// A swing refused before: thrown now if it can be, before anything else
/// tasks the ped this tick.
fn throw_queued(m: &Mod, p: &mut Puppet, ped: Guid) {
    let Some((target, at, tries)) = p.swing_queued else { return };
    if at.elapsed() > SWING_WAIT {
        p.swing_queued = None;
        p.swing_dropped += 1;
        m.log(&format!("puppet: a swing given up after {tries} tries"));
        return;
    }
    if !world::can_take_task(m, ped) {
        return;
    }
    if world::melee(m, ped, target).is_some() {
        swung(p);
        p.swing_retried += 1;
        m.log(&format!("puppet: a swing thrown at try {}", tries + 1));
    } else {
        p.swing_queued = Some((target, at, tries + 1));
    }
}

/// Whether `g` is a puppet's ped or vehicle (an NPC clone's too).
fn retired(g: Guid) -> bool {
    RETIRED.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(r, _, _)| *r == g)
}

pub fn is_puppet(g: Guid) -> bool {
    if retired(g) {
        return true;
    }
    let p = puppets();
    p.by_player.values().chain(p.by_object.values()).any(|p| p.ped.guid() == Some(g) || p.vehicle.guid() == Some(g))
}

/// NPC object `id`'s clone here, taken out of the puppets and left standing:
/// the object became ours, so its clone is now the real one.
pub fn take_npc(id: u32) -> Option<Guid> {
    puppets().by_object.remove(&id).and_then(|p| p.ped.guid())
}

pub fn set_on(m: &Mod, on: bool) {
    puppets().on = on;
    if !on {
        clear(m);
    }
}

/// Deletes every puppet.
pub fn clear(m: &Mod) {
    let all: Vec<Puppet> = {
        let mut p = puppets();
        let mut all: Vec<Puppet> = std::mem::take(&mut p.by_player).into_values().collect();
        all.extend(std::mem::take(&mut p.by_object).into_values());
        all
    };
    for p in all {
        remove(m, &p);
    }
    // The mod may be going: nothing is left waiting.
    bury(m, true);
}

fn remove(m: &Mod, p: &Puppet) {
    if let Some(g) = p.ped.guid() {
        retire(m, g);
    }
    if let Some(g) = p.vehicle.guid() {
        retire_car(m, g);
    }
}

/// Peds on their way out, and since when.
static RETIRED: Mutex<Vec<(Guid, Instant, bool)>> = Mutex::new(Vec::new());
const RETIRE_FOR: Duration = Duration::from_secs(2);

/// Takes a puppet's ped away: its tasks ended and it is hidden now, deleted a
/// little later. Deleted at once while walking, the game went on reading what
/// it had and faulted (shared people coming and going, 2026-12-09).
fn retire(m: &Mod, ped: Guid) {
    use larp_mod_api::{Args, natives as n};
    world::stop(m, ped);
    m.call(n::SET_ENTITY_VISIBLE, &Args::new().guid(ped).bool(false).bool(false));
    m.call(n::SET_ENTITY_COLLISION, &Args::new().guid(ped).bool(false).bool(false));
    m.call(n::FREEZE_ENTITY_POSITION, &Args::new().guid(ped).bool(true));
    RETIRED.lock().unwrap_or_else(|e| e.into_inner()).push((ped, Instant::now(), false));
}

/// Takes a car away the same way: hidden and frozen now, deleted a little
/// later, a few at a time. Deleted at once among a burst of others the game's
/// worker threads read a freed car and faulted (2026-12-09, in a city drive).
pub(crate) fn retire_car(m: &Mod, car: Guid) {
    use larp_mod_api::{Args, natives as n};
    m.call(n::SET_ENTITY_VISIBLE, &Args::new().guid(car).bool(false).bool(false));
    m.call(n::SET_ENTITY_COLLISION, &Args::new().guid(car).bool(false).bool(false));
    m.call(n::FREEZE_ENTITY_POSITION, &Args::new().guid(car).bool(true));
    m.call(n::SET_ENTITY_AS_MISSION_ENTITY, &Args::new().guid(car).bool(true).bool(true));
    let mut r = RETIRED.lock().unwrap_or_else(|e| e.into_inner());
    if !r.iter().any(|(g, _, _)| *g == car) {
        r.push((car, Instant::now(), true));
    }
}

/// Most retired things deleted in one tick: not a burst.
const BURY_MOST: usize = 3;

/// Deletes the retired whose time has come (`all`: every one), a few a tick.
fn bury(m: &Mod, all: bool) {
    let due: Vec<(Guid, bool)> = {
        let mut r = RETIRED.lock().unwrap_or_else(|e| e.into_inner());
        let mut due = Vec::new();
        let mut wait = Vec::new();
        for x in std::mem::take(&mut *r) {
            if all || (x.1.elapsed() >= RETIRE_FOR && due.len() < BURY_MOST) {
                due.push((x.0, x.2));
            } else {
                wait.push(x);
            }
        }
        *r = wait;
        due
    };
    for (g, car) in due {
        if world::exists(m, g) {
            world::delete(m, g, car);
        }
    }
}

/// How far ahead to show a player whose ping round trip is `rtt`: the one
/// way, all of it in a vehicle (its path is steady) and half on foot.
fn lead(rtt: Option<Duration>, driving: bool) -> Duration {
    let one_way = rtt.map_or(Duration::ZERO, |r| r / 2).min(LEAD_MOST);
    if driving { one_way } else { one_way / 2 }
}

/// The state `player` should show now: [`DELAY`] behind the newest on its
/// clock, less `lead` for what the network held it back.
pub fn sample(history: &VecDeque<(PlayerState, Instant)>, now: Instant, lead: Duration) -> Option<PlayerState> {
    sample_at(history, now, lead, 0.0)
}

/// The sender's clock against ours: the median of the recent states'. The least
/// delayed one followed the network's luckiest state and showed a car ahead
/// of where it was by the jitter times its speed; on a recorded drive with
/// +-60 ms jitter and some loss the median kept the mean error at 0.08 m where the
/// least delayed gave 0.41 m (`carries_a_recorded_drive`).
fn offset_of(history: &VecDeque<(PlayerState, Instant)>, now: Instant) -> f64 {
    let mut offsets: Vec<f64> = history
        .iter()
        .map(|(s, at)| -(now.saturating_duration_since(*at).as_secs_f64()) - f64::from(s.time) / 1000.0)
        .collect();
    if offsets.is_empty() {
        return f64::INFINITY;
    }
    offsets.sort_by(f64::total_cmp);
    offsets[offsets.len() / 2]
}

/// How far the steadied clock is from what the states say now. The least
/// delayed state changes as states come and go, and following it at once made
/// a driven car jump by the network's jitter times its speed: `kept` moves to
/// it at most [`SLEW`] a tick instead.
fn steady(kept: &mut Option<f64>, history: &VecDeque<(PlayerState, Instant)>, now: Instant) -> f64 {
    static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    let start = *START;
    let said = offset_of(history, now) + now.saturating_duration_since(start).as_secs_f64();
    if !said.is_finite() {
        return 0.0;
    }
    let next = match *kept {
        Some(k) if (said - k).abs() < 0.25 => k + (said - k).clamp(-SLEW, SLEW),
        _ => said,
    };
    *kept = Some(next);
    next - said
}

const SLEW: f64 = 0.001;

fn sample_at(history: &VecDeque<(PlayerState, Instant)>, now: Instant, lead: Duration, trim: f64) -> Option<PlayerState> {
    let offset = offset_of(history, now) + trim;
    sample_on_clock(history, lead.as_secs_f64() - DELAY.as_secs_f64() - offset)
}

fn sample_on_clock(history: &VecDeque<(PlayerState, Instant)>, t: f64) -> Option<PlayerState> {
    let newest = history.back()?;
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
    if a.vehicle_shared_id != b.vehicle_shared_id {
        // Boarding or switching physical vehicles is a discontinuity. Do not
        // blend the positions of two cars or carry the old car into the new seat.
        return Some(if t < time(b) { *a } else { *b });
    }
    s.pos = [lerp(a.pos[0], b.pos[0]), lerp(a.pos[1], b.pos[1]), lerp(a.pos[2], b.pos[2])];
    let turn = ((b.heading - a.heading + 540.0) % 360.0) - 180.0;
    s.heading = (a.heading + turn * k.min(1.0) + 360.0) % 360.0;
    s.speed = lerp(a.speed, b.speed);
    s.velocity = [lerp(a.velocity[0], b.velocity[0]), lerp(a.velocity[1], b.velocity[1]), lerp(a.velocity[2], b.velocity[2])];
    // A vehicle past its newest state is carried on from it.
    let past = (t - time(&newest.0)).min(EXTRAPOLATE) as f32;
    if past > 0.0 && newest.0.vehicle != 0 {
        carry(&mut s, history, past);
    }
    Some(s)
}

/// How long a stretch the turning is measured over (s): shorter is noisy,
/// longer is late.
const TREND: f64 = 0.2;

/// Moves `s` on `past` seconds from the newest state of a vehicle, going on
/// turning as it was. Its speed is held: carrying braking and speeding up
/// on as well erred more on recorded drives.
fn carry(s: &mut PlayerState, history: &VecDeque<(PlayerState, Instant)>, past: f32) {
    let Some((n, _)) = history.back() else { return };
    let level = |s: &PlayerState| s.velocity[0].hypot(s.velocity[1]);
    let along = |s: &PlayerState| s.velocity[1].atan2(s.velocity[0]);
    let (speed, start) = (level(n), along(n));
    let mut turn = 0.0;
    let older = history.iter().rev().find(|(o, _)| f64::from(n.time.saturating_sub(o.time)) / 1000.0 >= TREND);
    if let Some((o, _)) = older.filter(|(o, _)| o.vehicle == n.vehicle) {
        let dt = n.time.saturating_sub(o.time) as f32 / 1000.0;
        // Hardly moving, the velocity's direction means nothing.
        if speed > 2.0 && level(o) > 2.0 {
            let by = (along(n) - along(o) + 3.0 * std::f32::consts::PI) % std::f32::consts::TAU - std::f32::consts::PI;
            turn = (by / dt).clamp(-1.5, 1.5);
        }
    }
    let steps = (past / 0.02).ceil().max(1.0);
    let step = past / steps;
    let mut pos = [n.pos[0], n.pos[1], n.pos[2] + n.velocity[2] * past];
    for i in 0..steps as u32 {
        let at = (i as f32 + 0.5) * step;
        let a = start + turn * at;
        pos[0] += speed * a.cos() * step;
        pos[1] += speed * a.sin() * step;
    }
    let a = start + turn * past;
    s.pos = pos;
    s.velocity = [speed * a.cos(), speed * a.sin(), n.velocity[2]];
    // Speed is a magnitude; extrapolating the scalar separately can make it negative.
    s.speed = speed.hypot(n.velocity[2]);
    s.heading = (n.heading + (turn * past).to_degrees() + 360.0) % 360.0;
}

fn v3(p: [f32; 3]) -> Vector3 {
    Vector3::new(p[0], p[1], p[2])
}

/// Spawns, steers and removes puppets to match `view`; `shared` are the
/// shared objects' vehicles here (owner, vehicle, model). Gives back the
/// impacts the player gave puppets, for their players.
pub fn tick(m: &Mod, view: &View, local_model: u64, shared: &[(u32, Guid, u64, u32)]) -> Vec<Impact> {
    let mut hits = Vec::new();
    // As for spawns: nothing is made while the screen is faded out.
    if !puppets().on || !world::screen_faded_in(m) {
        return hits;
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
    let here = game::player_ped(m).and_then(|me| game::coords(m, me));
    for (id, history) in &view.history {
        if !view.players.contains_key(id) {
            continue;
        }
        let far = history.back().zip(here).is_some_and(|((s, _), here)| v3(s.pos).distance(here) > SHOWN);
        if far || history.back().is_some_and(|(_, at)| now.saturating_duration_since(*at) > STALE) {
            let old = puppets().by_player.remove(id);
            if let Some(p) = old {
                m.log(&format!("puppet: #{id} {}, taken away until they are", if far { "far off" } else { "not heard from" }));
                remove(m, &p);
            }
            continue;
        }
        let driving = history.back().is_some_and(|(s, _)| s.vehicle != 0);
        let trim = puppets().by_player.get_mut(id).map_or(0.0, |p| steady(&mut p.clock, history, now));
        let Some(s) = sample_at(history, now, lead(view.player_rtt.get(id).copied(), driving), trim) else { continue };
        // Other puppets' vehicles: a passenger's puppet rides in its driver's.
        let mut hosts: Vec<Host> = puppets()
            .by_player
            .iter()
            .filter(|(other, _)| *other != id)
            .filter_map(|(other, q)| match q.vehicle {
                Slot::Have { guid, model } => Some(Host { player: *other, vehicle: guid, model, shared: false, id: 0 }),
                _ => None,
            })
            .collect();
        hosts.extend(shared.iter().map(|&(player, vehicle, model, id)| Host { player, vehicle, model, shared: true, id }));
        // The car our player is in: someone riding with us sits in it.
        if let Some(car) = game::player_ped(m).and_then(|me| world::vehicle_of(m, me))
            && !hosts.iter().any(|h| h.vehicle == car)
            && let Some(model) = world::model_of(m, car)
        {
            hosts.push(Host { player: view.id.unwrap_or(0), vehicle: car, model, shared: false, id: 0 });
        }
        let mut p = puppets().by_player.remove(id).unwrap_or_else(Puppet::new);
        let rtt = view.player_rtt.get(id).copied();
        p.snapshot_age = history.back().map_or(Duration::ZERO, |(_, at)| now.saturating_duration_since(*at));
        p.last_rtt_ms = rtt.map_or(0.0, |r| r.as_secs_f32() * 1000.0);
        p.window.frame(*id, history, now, DELAY.saturating_sub(lead(rtt, driving)), rtt);
        let model = if s.model != 0 && world::model_valid(m, s.model) { s.model } else { local_model };
        p.look = view.looks.get(id).cloned().unwrap_or_default();
        step(m, &mut p, &s, model, &hosts, *id, EntityRef::Player(*id));
        if let Some(i) = p.impact.take() {
            hits.push(i);
        }
        puppets().by_player.insert(*id, p);
    }
    hits
}

/// The vehicles of other players' puppets here.
pub fn vehicles() -> Vec<Guid> {
    puppets().by_player.values().filter_map(|p| p.vehicle.guid()).collect()
}

/// Clones of other games' NPCs: made, steered and removed to match `view`'s
/// [`ObjectKind::Ped`] objects not ours. Gives back the impacts the player
/// gave them, for their owners.
pub fn tick_npcs(m: &Mod, view: &View) -> Vec<Impact> {
    bury(m, false);
    let mut hits = Vec::new();
    if !puppets().on || !world::screen_faded_in(m) {
        return hits;
    }
    let me = view.id;
    let theirs = |id: &u32| view.objects.get(id).is_some_and(|o| o.kind == ObjectKind::Ped && Some(o.owner) != me);
    let gone: Vec<Puppet> = {
        let mut p = puppets();
        // One handed to us is left for `crate::npcs` to take over later this
        // tick: removed here, the person vanished at every change of hands
        // and was shared anew, over and over.
        let handed = |id: &u32| view.objects.get(id).is_some_and(|o| o.kind == ObjectKind::Ped && Some(o.owner) == me);
        let ids: Vec<u32> = p.by_object.keys().copied().filter(|id| !theirs(id) && !handed(id)).collect();
        ids.iter().filter_map(|id| p.by_object.remove(id)).collect()
    };
    for p in &gone {
        remove(m, p);
    }
    let now = Instant::now();
    for (id, o) in &view.objects {
        if !theirs(id) {
            continue;
        }
        // Not made before its first state (where it is now, how it stands).
        let Some(s) = view.object_history.get(id).and_then(|h| sample(h, now, lead(view.player_rtt.get(&o.owner).copied(), h.back().is_some_and(|(s, _)| s.vehicle != 0)))) else { continue };
        let model = if world::model_valid(m, o.model) { o.model } else { continue };
        let mut p = puppets().by_object.remove(id).unwrap_or_else(Puppet::new);
        step(m, &mut p, &s, model, &[], o.owner, EntityRef::Object(*id));
        if let Some(i) = p.impact.take() {
            hits.push(i);
        }
        puppets().by_object.insert(*id, p);
    }
    hits
}

/// Keeps a puppet's health at its player's and counts what the player took
/// off it; kills it when its player is dead, and makes it again after.
/// False when the puppet is not to be steered this tick.
///
/// The puppet has its player's real health (and our player's max, the same
/// kind of character), so the game's melee treats it as it would anyone that
/// hurt: staggers, knock-downs, takedowns. What we take off it goes to its
/// player as an impact, and the puppet is put back to its player's health,
/// which the player's state then lowers.
fn fight(m: &Mod, p: &mut Puppet, ped: Guid, s: &PlayerState, npc: bool) -> bool {
    let want = i32::from(s.health).max(1);
    if s.flags & flags::DEAD != 0 {
        if !p.dead {
            m.log("puppet: its player died");
            world::set_health(m, ped, 0);
            p.dead = true;
        }
        p.doing = "dead";
        return false;
    }
    if p.dead {
        // Respawned: a new ped, where the player is now.
        m.log("puppet: its player respawned; a new ped");
        retire(m, ped);
        p.ped = Slot::None;
        p.dead = false;
        p.base = None;
        p.tasked = None;
        p.doing = "respawning";
        return false;
    }
    if world::is_dead(m, ped) {
        // Killed here while its player lives (a blow bigger than its
        // health): count it, and a new ped stands in. Not at once: one that
        // dies again and again (traffic, a fire) was deleted and made many
        // times a second, and the game faulted on the churn.
        let died = *p.died_at.get_or_insert_with(Instant::now);
        if p.base.is_some() && game::player_ped(m).is_some_and(|me| world::damaged_by(m, ped, me)) {
            p.hurt += p.base.take().unwrap_or(0);
        }
        if died.elapsed() < REMADE_AFTER {
            return false;
        }
        p.died_at = None;
        m.log("puppet: died here, its player did not; a new ped");
        retire(m, ped);
        p.ped = Slot::None;
        p.base = None;
        p.tasked = None;
        return false;
    }
    // In a group the player can fight, the game's own AI would fight back:
    // a puppet only does what its player does (a swing they threw plays for
    // SWING_HOLD), so a fight of its own is ended and the steering tasks it
    // again. Gently (`CLEAR_PED_TASKS`, at most every FIGHT_CLEAR_EVERY):
    // clearing a ped's tasks at once mid-melee with the player crashed the
    // game in the player's melee update (title+0x8119FD, 2026-12-07).
    throw_queued(m, p, ped);
    let swinging = p.swing_queued.is_some() || p.swung_at.is_some_and(|at| at.elapsed() < SWING_HOLD);
    // Near our player it reacts to events, so a hit plays the game's own
    // reaction on it; farther, it ignores them.
    let near = game::player_ped(m).and_then(|me| game::coords(m, me)).zip(game::coords(m, ped)).is_some_and(|(a, b)| a.distance(b) < REACT_RANGE);
    if near != p.events_open {
        world::block_events(m, ped, !near);
        p.events_open = near;
    }
    // A hit's reaction is the game's melee playing on it: left alone.
    let reacting = p.struck_at.is_some_and(|at| at.elapsed() < IMPACT_HOLD);
    if !swinging && !reacting && p.fight_cleared_at.is_none_or(|at| at.elapsed() >= FIGHT_CLEAR_EVERY) && world::in_combat(m, ped) {
        world::end_tasks(m, ped);
        p.fight_cleared_at = Some(Instant::now());
        p.tasked = None;
        p.fights_stopped += 1;
    }
    let Some(base) = p.base else {
        world::make_fightable(m, ped);
        p.liked = false;
        // A player's puppet has our player's max (the same kind of
        // character); an NPC its own health, as its owner's game has it.
        let max = if npc { want } else { game::player_ped(m).and_then(|me| world::max_health(m, me)).unwrap_or(200).max(want) };
        world::set_max_health(m, ped, max);
        world::set_health(m, ped, want);
        world::clear_damage(m, ped);
        let got = world::health(m, ped).unwrap_or(0);
        if got > 0 {
            m.log(&format!("puppet: health set to its player's, {got} of {max}"));
            p.base = Some(got);
        }
        return true;
    };
    let health = world::health(m, ped).unwrap_or(base);
    if health < base {
        let by_player = game::player_ped(m).is_some_and(|me| {
            world::damaged_by(m, ped, me) || world::vehicle_of(m, me).is_some_and(|v| world::damaged_by(m, ped, v))
        });
        if by_player {
            p.hurt += base - health;
            p.hurt_by_vehicle = game::player_ped(m).and_then(|me| world::vehicle_of(m, me)).is_some_and(|v| world::damaged_by(m, ped, v));
        }
        world::clear_damage(m, ped);
    }
    if health != want {
        // Back to its player's health: what we took off went to them.
        world::set_health(m, ped, want);
        p.base = world::health(m, ped).filter(|&h| h > 0).or(Some(want));
    }
    true
}

/// Moves `slot` on toward having an entity of `model` near `at`.
pub(crate) fn drive_slot(m: &Mod, slot: &mut Slot, vehicle: bool, model: u64, at: Vector3, heading: f32, driver: Option<Guid>) {
    let closest = |m: &Mod, at: Vector3| if vehicle { world::closest_vehicle(m, at, FIND_RADIUS, model) } else { world::closest_ped(m, at, FIND_RADIUS) };
    match *slot {
        Slot::Have { guid, model: had } => {
            if had != model || !world::exists(m, guid) {
                if world::exists(m, guid) {
                    if vehicle {
                        retire_car(m, guid);
                    } else {
                        retire(m, guid);
                    }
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
            if vehicle && someone_at(m, at, 3.0, driver) {
                return;
            }
            let before = closest(m, at);
            if vehicle {
                // One request for a spot at a time: two could not be told apart.
                if on_its_way(model, at) {
                    return;
                }
                // Not a crowd at once: joining a server with its traffic
                // shared asked for 50 to 60 cars in a minute and the game
                // stuttered all the while. One every 0.4 s; the rest wait.
                static LAST_CAR: Mutex<Option<Instant>> = Mutex::new(None);
                {
                    let mut last = LAST_CAR.lock().unwrap();
                    if last.is_some_and(|at| at.elapsed() < Duration::from_millis(400)) {
                        return;
                    }
                    *last = Some(Instant::now());
                }
                let there = crate::pool::vehicles().unwrap_or_default().into_iter().map(|g| (g.low, g.high)).collect();
                awaited().push(Awaited { model, at, since: Instant::now(), before: there });
            }
            m.log(&format!("puppet: asking for a {} of model {model:016x} at {at}", if vehicle { "vehicle" } else { "ped" }));
            let asked = if vehicle { world::request_vehicle(m, model, at, heading) } else { world::request_ped(m, model, at, heading) };
            *slot = if asked { Slot::Asked { model, at, before, since: Instant::now() } } else { Slot::Failed { since: Instant::now() } };
        }
        Slot::Asked { model: asked_model, at: asked_at, before, since } => {
            let player = game::player_ped(m);
            let by_list = if vehicle { made_car(m, asked_model, asked_at) } else { None };
            let found = by_list.or_else(|| closest(m, asked_at)).filter(|g| {
                Some(*g) != before
                    && Some(*g) != player
                    && !is_puppet(*g)
                    && !retired(*g)
                    && !crate::objects::is_object(*g)
                    && !crate::is_ours(*g)
                    && world::model_of(m, *g) == Some(asked_model)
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
                    if vehicle {
                        m.call(larp_mod_api::natives::SET_ENTITY_AS_MISSION_ENTITY, &larp_mod_api::Args::new().guid(guid).bool(true).bool(true));
                        awaited().retain(|w| !(w.model == asked_model && w.at.distance(asked_at) < 0.1));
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

fn step(m: &Mod, p: &mut Puppet, s: &PlayerState, model: u64, hosts: &[Host], player: u32, entity: EntityRef) {
    let target = v3(s.pos);
    let in_vehicle = s.flags & flags::IN_VEHICLE != 0 && s.vehicle != 0;
    if p.ped.guid().is_none() {
        p.weapon = 0;
    }
    drive_slot(m, &mut p.ped, false, model, target, s.heading, None);
    let Some(ped) = p.ped.guid() else {
        p.doing = "spawning";
        return;
    };
    if matches!(entity, EntityRef::Object(_)) && NPC_BARE.load(std::sync::atomic::Ordering::Relaxed) {
        p.doing = "bare";
        return;
    }
    if !p.look.is_empty() {
        crate::timed(m, "dressing a puppet", || crate::outfit::dress(m, &mut p.dressed, ped, &p.look));
    }
    // Its player's health is theirs to keep (their game applies the hits):
    // here the puppet only carries the buffer.
    p.health = s.health;
    if !fight(m, p, ped, s, matches!(entity, EntityRef::Object(_))) {
        return;
    }
    if s.weapon != p.weapon && p.armed_at.is_none_or(|at| at.elapsed() >= ARM_EVERY) {
        p.armed_at = Some(Instant::now());
        if world::set_weapon(m, ped, s.weapon) {
            p.weapon = s.weapon;
        }
    }
    struck(m, p, ped, entity);
    // A player in a vehicle is liked, so that others get in beside them; on
    // foot they can be fought.
    if !matches!(entity, EntityRef::Object(_)) && p.liked != in_vehicle {
        if in_vehicle {
            world::make_liked(m, ped);
        } else {
            world::make_fightable(m, ped);
        }
        p.liked = in_vehicle;
    }
    // A passenger rides in any puppet's or shared vehicle of its model
    // nearby, a driver in a shared object (the game's objects steer that).
    // At a high ping the car here and the player's place drift apart, and the
    // car changes hands a round trip after they get in: a copy of their own
    // made then lands on top of the car and throws everyone about. So the car
    // they are in is kept, and a driver takes one with a free wheel before it
    // is theirs.
    let passenger = in_vehicle && s.seat >= 0;
    let ride = |h: &&Host| {
        if s.vehicle_shared_id != 0 { return h.id == s.vehicle_shared_id && h.model == s.vehicle; }
        if h.model != s.vehicle || !(passenger || h.shared) {
            return false;
        }
        let theirs = h.player == player;
        let kept = p.riding == Some(h.vehicle);
        let reach = if kept || (h.shared && theirs) { RIDE_KEPT } else { RIDE_NEAR };
        game::coords(m, h.vehicle).is_some_and(|c| c.distance(target) < reach)
            && (passenger || theirs || kept || world::ped_in_seat(m, h.vehicle, -1).is_none_or(|at| at == ped))
    };
    let found = hosts.iter().find(|h| p.riding == Some(h.vehicle) && ride(h)).or_else(|| hosts.iter().find(ride));
    if in_vehicle && let Some(host) = found {
        // A passenger rides in the driver's puppet vehicle; its own copy
        // (if it had one before the driver's came) goes.
        if let Some(own) = p.vehicle.guid() {
            if !game::player_ped(m).is_some_and(|me| world::vehicle_of(m, me) == Some(own)) { retire_car(m, own); }
            p.vehicle = Slot::None;
        }
        let check_due = p.seated_check.is_none_or(|at| at.elapsed() > Duration::from_secs(1)) || p.riding != Some(host.vehicle);
        if check_due {
            p.seated_check = Some(Instant::now());
            if world::seat_of(m, ped, host.vehicle) == Some(s.seat) {
                p.boarding = None;
                p.seat_miss = None;
            } else {
                let since = *p.seat_miss.get_or_insert_with(Instant::now);
                if since.elapsed() > Duration::from_secs(4) && p.seat_said.is_none_or(|at| at.elapsed() > Duration::from_secs(20)) {
                    p.seat_said = Some(Instant::now());
                    let near = game::coords(m, host.vehicle).map_or(-1.0, |c| c.distance(target));
                    let now_in = world::vehicle_of(m, ped) == Some(host.vehicle);
                    crate::stats::event(format!(
                        "ev=seat_stuck seat={} in_car={} boarding={} speed={:.0} car_m={:.1} secs={:.0}",
                        s.seat, u8::from(now_in), u8::from(p.boarding.is_some()), s.speed, near, since.elapsed().as_secs_f32()
                    ));
                }
                // In by the door while the car stands; put in the seat if it
                // moves off or the way in does not get there.
                match p.boarding {
                    Some((car, since)) if car == host.vehicle && since.elapsed() < BOARD_FOR && s.speed < 1.0 => {}
                    None if s.speed < 1.0 => {
                        world::board(m, ped, host.vehicle, i32::from(s.seat));
                        p.boarding = Some((host.vehicle, Instant::now()));
                    }
                    _ => world::put_in(m, ped, host.vehicle, i32::from(s.seat)),
                }
            }
        }
        p.riding = Some(host.vehicle);
        let _ = host.player;
        p.doing = "riding";
        return;
    }
    p.riding = None;
    p.boarding = None;
    if in_vehicle && (passenger || s.vehicle_shared_id != 0) {
        let since = *p.seat_miss.get_or_insert_with(Instant::now);
        if since.elapsed() > Duration::from_secs(3) && p.seat_said.is_none_or(|at| at.elapsed() > Duration::from_secs(20)) {
            p.seat_said = Some(Instant::now());
            crate::stats::event(format!("ev=no_host_car id={} seat={} hosts={} speed={:.0} secs={:.0}", s.vehicle_shared_id, s.seat, hosts.len(), s.speed, since.elapsed().as_secs_f32()));
        }
    } else {
        p.seat_miss = None;
    }
    if in_vehicle && s.vehicle_shared_id != 0 {
        // Known identity: never manufacture a clone while the corresponding object streams in.
        if let Some(g) = p.vehicle.guid() && !game::player_ped(m).is_some_and(|me| world::vehicle_of(m, me) == Some(g)) { retire_car(m, g); }
        p.vehicle = Slot::None;
        p.doing = "waiting for identified vehicle";
        return;
    }
    if in_vehicle {
        // The driver, or a passenger whose driver has no puppet vehicle
        // here: it drives a copy of its own.
        if p.vehicle.guid().is_none() {
            p.doors = 0;
            p.engine = None;
        }
        drive_slot(m, &mut p.vehicle, true, s.vehicle, target, s.heading, Some(ped));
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
        retire_car(m, veh);
        p.vehicle = Slot::None;
        p.tasked = None;
    }
    if s.flags & flags::SHOOTING != 0 && s.aim != [0.0; 3] && p.shot_at.is_none_or(|at| at.elapsed() >= SHOT_EVERY) {
        p.shot_at = Some(Instant::now());
        world::shoot(m, ped, v3(s.aim), s.weapon);
    }
    // Crouching only while standing: a crouch task would end a walk.
    let still = s.flags & (flags::WALKING | flags::RUNNING | flags::SPRINTING) == 0;
    if s.flags & flags::CROUCHING != 0 && s.flags & flags::AIMING == 0 && still {
        if p.ducked_at.is_none_or(|at| at.elapsed() >= DUCK_FOR) {
            p.ducked_at = Some(Instant::now());
            world::duck(m, ped, DUCK_FOR.as_millis() as i32 + 250);
        }
        p.doing = "crouched";
        p.tasked = None;
        return;
    }
    p.ducked_at = None;
    if matches!(entity, EntityRef::Object(_)) && !NPC_TASKS.load(std::sync::atomic::Ordering::Relaxed) {
        // Put along its path with no tasks of its own (it slides).
        if game::coords(m, ped).is_some_and(|c| c.distance(target) > 0.15) {
            world::set_coords(m, ped, target);
            world::set_heading(m, ped, s.heading);
        }
        p.doing = "placed";
        return;
    }
    steer_on_foot(m, p, ped, s);
}

/// Whether other games' people walk by go-to tasks (`mod sixm npctasks off`
/// places them instead), to tell the tasks' faults apart.
static NPC_TASKS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Other games' people are only made, nothing else (`mod sixm npcbare`).
static NPC_BARE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_npc_bare(on: bool) -> String {
    NPC_BARE.store(on, std::sync::atomic::Ordering::Relaxed);
    format!("NPC clones only made: {on}")
}

pub fn set_npc_tasks(on: bool) -> String {
    NPC_TASKS.store(on, std::sync::atomic::Ordering::Relaxed);
    format!("NPC clones walk by tasks: {on}")
}

fn steer_on_foot(m: &Mod, p: &mut Puppet, ped: Guid, s: &PlayerState) {
    let Some(at) = game::coords(m, ped) else { return };
    let target = v3(s.pos);
    let error = at.distance(target);
    p.note(error);
    // How far off is too far grows with the speed: a runner's state is farther
    // off without anything wrong (MTA's warp distance does the same).
    let snap = SNAP_ON_FOOT + s.speed;
    // A ped that sits lower than its player with the player not climbing is
    // sunk into the ground (MTA's under-floor fix): put up to their height
    // once that has lasted a third of a second.
    let sunk = target.z - at.z;
    let climbing = p.prev_target_z.is_some_and(|z| (z - target.z).abs() > 0.01);
    p.prev_target_z = Some(target.z);
    if sunk > 0.4 && sunk < 10.0 && !climbing && s.flags & flags::RAGDOLL == 0 {
        let since = *p.sunk_since.get_or_insert_with(Instant::now);
        if since.elapsed() > Duration::from_millis(350) {
            world::set_coords(m, ped, Vector3::new(at.x, at.y, target.z));
            p.sunk_since = None;
            p.tasked = None;
            return;
        }
    } else {
        p.sunk_since = None;
    }
    let reacting = p.struck_at.is_some_and(|at| at.elapsed() < IMPACT_HOLD);
    let down = s.flags & flags::RAGDOLL != 0;
    if (reacting || down) && error <= snap * if down { 2.0 } else { 1.0 } {
        // Its own reaction to what we did plays (or its player is down):
        // steering now would stand it up mid-fall.
        p.doing = if down { "ragdolled" } else { "reacting" };
        p.tasked = None;
        return;
    }
    if (p.swing_queued.is_some() || p.swung_at.is_some_and(|at| at.elapsed() < SWING_HOLD)) && error <= snap {
        // Its player's swing is playing: a go-to now would cut it short.
        p.doing = "swinging";
        p.tasked = None;
        return;
    }
    if p.jumped_at.is_some_and(|at| at.elapsed() < JUMP_HOLD) && error <= snap {
        // In the air: a go-to now would cut the jump short. Re-task on landing.
        p.doing = "jumping";
        p.tasked = None;
        return;
    }
    if error > snap {
        p.snaps += 1;
        world::set_coords(m, ped, target);
        world::set_heading(m, ped, s.heading);
        p.tasked = None;
        p.doing = "put in place";
        return;
    }
    // A task only when the ped can take one: not just made, not dead,
    // ragdolling, falling or getting up (a refused task faults the title's
    // task helper).
    let since = match p.ped_since {
        Some((g, at)) if g == ped => at,
        _ => {
            p.ped_since = Some((ped, Instant::now()));
            Instant::now()
        }
    };
    if since.elapsed() < FRESH || !world::can_take_task(m, ped) {
        p.held += 1;
        p.doing = "waiting to be steerable";
        p.tasked = None;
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
    if s.flags & flags::AIMING != 0 && s.aim != [0.0; 3] {
        let aim = v3(s.aim);
        let r = s.heading.to_radians();
        let lead = if pace > 0.0 { (s.speed * 0.75).max(1.5) } else { 0.0 };
        let up = if pace > 0.0 { 0.0 } else { world::STAND };
        let to = Vector3::new(target.x - r.sin() * lead, target.y + r.cos() * lead, target.z + up);
        let due = p.aiming.is_none_or(|(at, was, was_pace)| {
            let moved = was.distance(aim) > AIM_MOVED || was_pace != pace || (pace > 0.0 && at.elapsed() >= RETASK);
            moved && at.elapsed() >= AIM_EVERY || at.elapsed() >= AIM_AGAIN || error > 1.5 && at.elapsed() >= RETASK / 2
        });
        if due {
            if world::go_aiming(m, ped, to, aim, pace.max(1.0), if pace > 0.0 { 0.25 } else { 0.0 }).is_some() {
                p.aiming = Some((Instant::now(), aim, pace));
                p.tasked = None;
                p.doing = "aiming";
                return;
            }
            // The native is gone for this run: walk as before.
        } else {
            p.doing = "aiming";
            return;
        }
    } else if p.aiming.take().is_some() {
        // The weapon comes down; the go-to below starts again.
        world::end_tasks(m, ped);
        p.tasked = None;
    }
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

/// Our player, on foot (not `driver`), within `radius` of `at`. Passers-by
/// do not count: each game has its own, and a puppet car braking for one the
/// driver never saw falls far behind.
fn someone_at(m: &Mod, at: Vector3, radius: f32, driver: Option<Guid>) -> bool {
    let on_foot = |g: Guid| Some(g) != driver && !game::in_any_vehicle(m, g).unwrap_or(false);
    let player = game::player_ped(m).filter(|p| on_foot(*p)).and_then(|p| game::coords(m, p));
    let near = |c: Vector3| {
        let (dx, dy, dz) = (c.x - at.x, c.y - at.y, c.z - at.z);
        dx * dx + dy * dy <= radius * radius && dz.abs() < 3.0
    };
    player.is_some_and(near)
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

/// The front wheels' angle (radians, left positive) for the turn `s` is
/// making: from how fast its heading changes at its speed, eased. `kept` is
/// the heading, when, and the angle last time.
fn wheel_angle(kept: &mut Option<(f32, Instant, f32)>, s: &PlayerState, now: Instant) -> f32 {
    /// Between the axles (m), an ordinary car's.
    const WHEELBASE: f32 = 2.9;
    let Some((heading, at, angle)) = *kept else {
        *kept = Some((s.heading, now, 0.0));
        return 0.0;
    };
    let dt = now.saturating_duration_since(at).as_secs_f32();
    // Measured over a little while: one frame's change is mostly noise.
    if dt < 0.05 {
        return angle;
    }
    let turn = ((s.heading - heading + 540.0) % 360.0) - 180.0;
    let (sin, cos) = s.heading.to_radians().sin_cos();
    let forward = -sin * s.velocity[0] + cos * s.velocity[1];
    let want = if forward.abs() > 1.0 { (WHEELBASE * turn.to_radians() / dt / forward).atan().clamp(-0.6, 0.6) } else { 0.0 };
    let angle = angle + (want - angle) * 0.5;
    *kept = Some((s.heading, now, angle));
    angle
}

/// `mod sixm cardebug`: lines left to log about how a puppet car moves, tick by tick.
pub static CARDEBUG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub static CARGAIN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x40000000); // 2.0

fn yaw_fraction(dt: f32) -> f32 {
    1.0 - 0.75_f32.powf(30.0 * dt)
}

fn freshness(age: Duration, speed: f32) -> f32 {
    // A stationary registered car only sends a heartbeat each second.
    let grace = if speed < 0.3 { 1.25 } else { 0.20 };
    (1.0 - (age.as_secs_f32() - grace).max(0.0) / 0.20).clamp(0.0, 1.0)
}

// Limit the entire vector, not each axis independently. A lateral impulse
// from the local contact solver is recovered over time, not erased in one tick.
fn bounded_velocity(current: Vector3, goal: Vector3, budget: f32) -> Vector3 {
    let (x,y,z) = (goal.x-current.x, goal.y-current.y, goal.z-current.z);
    let k = (budget / x.hypot(y).hypot(z).max(0.0001)).clamp(0.0,1.0);
    Vector3::new(current.x+k*x, current.y+k*y, current.z+k*z)
}

fn steer_vehicle(m: &Mod, p: &mut Puppet, veh: Guid, s: &PlayerState) {
    if game::player_ped(m).is_some_and(|me| world::ped_in_seat(m, veh, -1) == Some(me)) {
        p.physics_tick = None;
        p.doing = "local driver";
        return;
    }
    let now = Instant::now();
    let dt = p.physics_tick.replace(now).map_or(1.0/30.0, |prev| now.saturating_duration_since(prev).as_secs_f32().min(0.10));
    let weight = freshness(p.snapshot_age, s.speed);
    if weight == 0.0 {
        p.doing = "stale: local physics";
        return;
    }
    crate::damage::follow(m, veh, s);
    for door in 0..world::DOORS {
        if (p.doors ^ s.doors) & 1 << door != 0 {
            world::set_door(m, veh, door, s.doors & 1 << door != 0);
        }
    }
    p.doors = s.doors;
    // A moving car runs, whatever the sender says.
    let engine = s.flags & flags::ENGINE != 0 || s.speed > 1.0;
    if p.engine.is_none() {
        world::keep_whole(m, veh);
    }
    if p.engine != Some(engine) {
        world::set_engine(m, veh, engine);
        p.engine = Some(engine);
    }
    let Some(at) = game::coords(m, veh) else { return };
    let target = v3(s.pos);
    let error = at.distance(target);
    p.note(error);
    let driver = p.ped.guid();
    // The game moves a car 30 times a second and our ticks come at the frame
    // rate: every other read shows the same place. Only a read that changed is
    // acted on, and a car that does not move at all for a quarter of a second
    // while its driver is going fast is stuck (a new copy sat still for a second
    // with its velocity set, then moved after being put in place).
    let fresh = p.last_at.is_none_or(|a| a.distance(at) > 0.001);
    if fresh {
        p.last_at = Some(at);
        p.fresh_time = Some(Instant::now());
        p.still_since = None;
    } else if p.still_since.is_none() {
        p.still_since = Some(Instant::now());
    }
    let stuck = p.still_since.is_some_and(|t| t.elapsed() > Duration::from_millis(250));
    // The place read is stale every other tick (the game moves the car 30
    // times a second): carried on by the time since it last changed, so the gap
    // the velocity closes does not swing from tick to tick.
    let ahead = p.fresh_time.map_or(0.0, |t| t.elapsed().as_secs_f32().min(0.05));
    let at = if fresh || s.speed < 3.0 { at } else { Vector3::new(at.x + s.velocity[0] * ahead, at.y + s.velocity[1] * ahead, at.z) };
    let moving = world::velocity(m, veh);
    if s.speed > 8.0 && CARDEBUG.load(std::sync::atomic::Ordering::Relaxed) > 0 {
        static LAST: Mutex<Option<(Instant, Vector3)>> = Mutex::new(None);
        let now = Instant::now();
        if let Some((t0, a0)) = LAST.lock().unwrap().replace((now, at)) {
            let dt = now.duration_since(t0).as_secs_f32().max(0.0005);
            CARDEBUG.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
            m.log(&format!(
                "cardbg: dt {:.0} ms, moved {:.2} m = {:.1} m/s, game says {:.1}, sender {:.1}, error {:.1}",
                dt * 1000.0, a0.distance(at), a0.distance(at) / dt, moving.x.hypot(moving.y), s.speed, error
            ));
        }
    }
    if let Some(last) = p.shake.0 {
        let (flat, up) = ((moving.x - last.x).hypot(moving.y - last.y), (moving.z - last.z).abs());
        p.shake.1 += flat;
        p.shake.2 += up;
        p.shake.3 += 1;
        p.window.drove(error, flat, up);
    }
    p.shake.0 = Some(moving);
    // A puppet car is pushed along the sender's path whatever is in it: it
    // stops for anyone on foot in its way (the player, a spawn, anyone),
    // and is not put in place onto someone.
    // The driver's velocity, plus what closes the gap in about half a second.
    let gain = f32::from_bits(CARGAIN.load(std::sync::atomic::Ordering::Relaxed));
    // Height is left to the car's own wheels and weight unless the sender is
    // flying or it is well off theirs: forced, the car floats. A fast car on
    // a hill climbs several metres a second with its wheels down, and the
    // place carried on over a long delay is a little above or below the road.
    let climb = 2.5 + 0.2 * s.velocity[0].hypot(s.velocity[1]);
    let grounded = (target.z - at.z).abs() < 2.0 && s.velocity[2].abs() < climb;
    let v = Vector3::new(
        s.velocity[0] + (target.x - at.x) * gain,
        s.velocity[1] + (target.y - at.y) * gain,
        if grounded { moving.z } else { s.velocity[2] + (target.z - at.z) * gain },
    );
    let snap_at = SNAP_IN_VEHICLE + SNAP_PER_SPEED * s.speed;
    // A car that sits lower than its driver's with no climb in it is sunk into
    // the road: put up to the driver's height, after two ticks in a row so that
    // a bump does not do it.
    let sunk = target.z - at.z;
    if sunk > 0.4 && sunk < 10.0 && s.velocity[2].abs() < 0.01 {
        p.force_z += 1;
        if p.force_z > 2 {
            world::set_coords(m, veh, Vector3::new(at.x, at.y, target.z));
            p.force_z = 0;
        }
    } else {
        p.force_z = 0;
    }
    let why = if someone_ahead(m, v, at, driver) {
        Some("stopped for someone ahead")
    } else if error > snap_at && someone_at(m, target, 3.0, driver) {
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
    if error > snap_at && weight >= 0.99 {
        p.snaps += 1;
        p.window.snapped();
        crate::stats::event(format!(
            "ev=snap err_m={:.1} speed={:.0} riding={} rtt_ms={:.0}",
            error,
            s.speed,
            u8::from(game::player_ped(m).and_then(|me| world::vehicle_of(m, me)) == Some(veh)),
            p.last_rtt_ms
        ));
        world::set_coords(m, veh, target);
        world::set_heading(m, veh, s.heading);
        p.doing = "vehicle put in place";
        return;
    }
    if stuck && weight >= 0.99 && s.speed > 5.0 && error > 3.0 && p.freed_at.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
        p.freed_at = Some(Instant::now());
        p.still_since = None;
        crate::stats::event(format!(
            "ev=freed err_m={:.1} speed={:.0} riding={} rtt_ms={:.0}",
            error,
            s.speed,
            u8::from(game::player_ped(m).and_then(|me| world::vehicle_of(m, me)) == Some(veh)),
            p.last_rtt_ms
        ));
        world::set_coords(m, veh, target);
        world::set_heading(m, veh, s.heading);
        p.doing = "vehicle freed";
        return;
    }
    // The front wheels as the path turns: pushed along, nothing else moves
    // them, and they stayed at whatever angle they had.
    let guessed = wheel_angle(&mut p.steering, s, Instant::now());
    let angle = match crate::drive::unpack(s) {
        Some((steer, handbrake)) => {
            crate::drive::handbrake(m, veh, handbrake);
            crate::drive::angle(steer, s.speed)
        }
        None => guessed,
    };
    // A small heading error is left to the wheels: a car that is moving is
    // turned by its steering, and only a larger one by writing its rotation
    // (below). Written every tick at the 20 Hz we are sent, a rotation reset
    // the car's hold on the road; the game itself starts correcting at 2.9
    // degrees for that reason, and FiveM raised that to 4.6 for the same.
    let moving_fast = s.speed > 3.0;
    let off = world::heading(m, veh).map_or(0.0, |h| ((s.heading - h + 540.0) % 360.0) - 180.0);
    let angle = if moving_fast && off.abs() <= HEADING_DEAD_BAND { (angle + off.to_radians() * 0.5).clamp(-0.6, 0.6) } else { angle };
    world::steer(m, veh, angle);
    // A parked car that is where it should be is left alone.
    let parked = s.speed < 0.3 && grounded && (target.x - at.x).hypot(target.y - at.y) < 0.35;
    if !parked {
        let cmd = bounded_velocity(moving, v, 28.0 * dt * weight);
        p.last_write = Some((moving,cmd));
        world::set_velocity(m, veh, cmd);
    }
    // Heading eased a quarter of the way each tick. Pitch and roll are left to the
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
                // Small steps often: a 2 degree dead band with half-way
                // jumps showed as twitching in every bend.
                if turn.abs() > if parked { 2.0 } else if moving_fast { HEADING_DEAD_BAND } else { 0.4 } {
                    // Turned with its pitch and roll kept, so it stays as it
                    // lies on the road.
                    let next = (h + turn * yaw_fraction(dt) * weight + 360.0) % 360.0;
                    match world::rotation(m, veh) {
                        Some(r) => world::set_rotation(m, veh, Vector3::new(r.x, r.y, next)),
                        None => {
                            world::set_heading(m, veh, next);
                        }
                    }
                }
            }
        }
    }
    p.doing = "driving";
}

/// One line per puppet, for `mod sixm puppets`.
/// One line a player for the flight recorder: what each puppet did, what it
/// was told, and how far apart those were. `me` is where we are.
pub fn flight(m: &Mod, view: &View, me: Option<Vector3>) -> Vec<String> {
    let p = puppets();
    p.by_player
        .iter()
        .map(|(id, q)| {
            let rtt = view.player_rtt.get(id).map_or(-1, |r| r.as_millis() as i64);
            let state = view.states.get(id).map_or("nostate".to_string(), |(s, at)| {
                format!(
                    "st={:.1},{:.1},{:.1} spd={:.1} hd={:.0} seat={} veh={:x} fl={:x} hp={} age={}",
                    s.pos[0], s.pos[1], s.pos[2], s.speed, s.heading, s.seat, s.vehicle & 0xffff_ffff, s.flags, s.health, at.elapsed().as_millis()
                )
            });
            let ped = q.ped.guid();
            let at = ped.and_then(|g| game::coords(m, g));
            let shown = at.map_or("none".to_string(), |c| format!("{:.1},{:.1},{:.1}", c.x, c.y, c.z));
            let away = match (at, me) {
                (Some(a), Some(b)) => a.distance(b),
                _ => -1.0,
            };
            let in_car = ped.and_then(|g| world::vehicle_of(m, g)).is_some();
            let car = q.vehicle.guid().and_then(|g| game::coords(m, g)).map_or("none".to_string(), |c| format!("{:.1},{:.1},{:.1}", c.x, c.y, c.z));
            format!(
                "p{id} do={} err={:.2} shown={shown} car={car} in_car={} ride={} look={} dressed={} snaps={} held={} rtt={rtt} away={away:.0} {state}",
                q.doing.replace(' ', "_"),
                q.error,
                u8::from(in_car),
                u8::from(q.riding.is_some()),
                q.look.len(),
                q.dressed.count(),
                q.snaps,
                q.held
            )
        })
        .collect()
}

pub fn report(view: &View) -> String {
    let mut p = puppets();
    let mut lines = vec![format!(
        "puppets {} ({} players with a state); {} NPC clones",
        if p.on { "on" } else { "off" },
        view.history.len(),
        p.by_object.len()
    )];
    for (id, q) in p.by_player.iter_mut() {
        let name = view.players.get(id).map_or("?", |i| i.name.as_str());
        let ped = q.ped.guid().map_or(format!("{:?}", q.ped).chars().take(40).collect(), |g| g.to_string());
        let veh = q.vehicle.guid().map(|g| format!(" vehicle {g}")).unwrap_or_default();
        let mean = if q.ticks > 0 { q.error_sum / q.ticks as f32 } else { 0.0 };
        let (_, flat, up, n) = std::mem::replace(&mut q.shake, (None, 0.0, 0.0, 0));
        if n > 0 {
            lines.push(format!("#{id} car shake a tick: flat {:.3} up {:.3} m/s over {n}", flat / n as f32, up / n as f32));
        }
        lines.push(format!(
            "#{id} {name}: ped {ped}{veh}; {} {:.2} m off; since the last report {} ticks, error mean {mean:.2} max {:.2} m, {} put in place, {} stopped for someone, {} jumps, {} held back, {} swings ({} on a later try, {} given up), {} fights of its own stopped; {} impacts given",
            q.doing, q.error, q.ticks, q.error_max, q.snaps, q.yields, q.jumps, q.held, q.swings, q.swing_retried, q.swing_dropped, q.fights_stopped, q.impacts
        ));
        (q.ticks, q.error_sum, q.error_max, q.snaps, q.yields, q.jumps, q.held, q.swings, q.fights_stopped) = (0, 0.0, 0.0, 0, 0, 0, 0, 0, 0);
        (q.swing_retried, q.swing_dropped) = (0, 0);
    }
    lines.join("\n")
}

/// The hit the game gave puppet `ped` (of player `player`) this tick, as
/// [`fight`] counted it: an impact for its player, with our weapon and the
/// bone the game says it hit.
fn struck(m: &Mod, p: &mut Puppet, ped: Guid, target: EntityRef) {
    let damage = std::mem::take(&mut p.hurt);
    let by_vehicle = std::mem::take(&mut p.hurt_by_vehicle);
    if damage <= 0 {
        return;
    }
    let Some(me) = game::player_ped(m) else { return };
    let Some(at) = game::coords(m, ped) else { return };
    let kind = if by_vehicle {
        ImpactKind::Vehicle
    } else if game::coords(m, me).is_some_and(|c| c.distance(at) > MELEE_RANGE) {
        ImpactKind::Bullet
    } else {
        ImpactKind::Melee
    };
    let mut impact = Impact::hit(0, kind, damage, if by_vehicle { 0 } else { world::weapon(m, me) }, [at.x, at.y, at.z]);
    impact.target = target;
    impact.bone = world::last_damage_bone(m, ped).unwrap_or(-1);
    p.impact = Some(impact);
    p.struck_at = Some(Instant::now());
    p.impacts += 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replica_response_is_time_based_and_contact_bounded() {
        let remain = |fps: u32| (1.0 - yaw_fraction(1.0 / fps as f32)).powi(fps as i32);
        assert!((remain(30)-remain(120)).abs()<1e-5);
        let v = bounded_velocity(Vector3::new(4.0,3.0,-2.0),Vector3::new(0.0,0.0,-2.0),1.0);
        assert!((v.x-3.2).abs()<0.001 && (v.y-2.4).abs()<0.001 && v.z == -2.0);
        assert_eq!(freshness(Duration::from_millis(1000),0.0),1.0);
        assert_eq!(freshness(Duration::from_millis(600),20.0),0.0);
    }

    #[test]
    fn changing_registered_vehicles_is_not_a_position_blend() {
        let now=Instant::now();
        let state=|time, id, x| PlayerState {time, vehicle: 9, vehicle_shared_id: id, pos: [x,0.0,0.0], ..Default::default()};
        let history=VecDeque::from([(state(1000,21,0.0),now),(state(1100,22,100.0),now)]);
        assert_eq!(sample_on_clock(&history,1.075).unwrap().pos[0],0.0);
        assert_eq!(sample_on_clock(&history,1.1).unwrap().vehicle_shared_id,22);
    }

    #[test]
    fn extrapolated_braking_cannot_create_negative_speed() {
        let now=Instant::now();
        let state=|time, speed| PlayerState {time, speed, vehicle: 1, velocity: [speed,0.0,0.0], ..Default::default()};
        let history=VecDeque::from([(state(0,12.0),now-Duration::from_millis(50)),(state(50,1.0),now)]);
        let s=sample(&history, now+Duration::from_millis(300),Duration::ZERO).unwrap();
        assert!((s.speed-1.0).abs()<0.001);
    }

    /// How far off (m) the shown place is, for a car on `path` (seconds to
    /// x, y) whose states take `delay` to arrive: carried straight on, and
    /// carried on turning. Mean and worst of each.
    fn errors(path: impl Fn(f32) -> [f32; 2], seconds: f32, delay: f32) -> [(f32, f32); 2] {
        errors_jittery(path, seconds, delay, 0)
    }

    /// As [`errors`], the network's delay varying by up to `jitter` ms either way
    /// from state to state, and one state in twenty lost when `jitter` is set.
    fn errors_jittery(path: impl Fn(f32) -> [f32; 2], seconds: f32, delay: f32, jitter: u32) -> [(f32, f32); 2] {
        let state = |ms: u32| {
            let t = ms as f32 / 1000.0;
            let (a, b, p) = (path((t - 0.025).max(0.0)), path(t + 0.025), path(t));
            let dt = t + 0.025 - (t - 0.025).max(0.0);
            PlayerState { time: ms, pos: [p[0], p[1], 0.0], velocity: [(b[0] - a[0]) / dt, (b[1] - a[1]) / dt, 0.0], vehicle: 1, ..PlayerState::default() }
        };
        let mut sums = [(0.0f32, 0.0f32); 2];
        let mut count = 0.0;
        let base = Instant::now();
        let mut ms = 1000;
        let mut kept = None;
        while (ms as f32) < seconds * 1000.0 {
            let now = base + Duration::from_millis(u64::from(ms)) + Duration::from_secs_f32(delay);
            let late = |at: u32| -> i64 {
                if jitter == 0 { return 0 }
                (i64::from(at / 50).wrapping_mul(2654435761) % (2 * i64::from(jitter) + 1)).abs() - i64::from(jitter)
            };
            let lost = |at: u32| jitter > 0 && (at / 50) % 20 == 7;
            let history: VecDeque<_> = (0..40u32)
                .rev()
                .map(|i| (ms / 50 * 50u32).saturating_sub(i * 50))
                .filter(|&at| !lost(at))
                .map(|at| (state(at), base + Duration::from_millis((i64::from(at) + late(at)).max(0) as u64) + Duration::from_secs_f32(delay)))
                .filter(|(_, arrived)| *arrived <= now)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .take(20)
                .rev()
                .collect();
            let lead = lead(Some(Duration::from_secs_f32(delay * 2.0)), true);
            let shown = ms as f32 / 1000.0 + (lead.as_secs_f32() - DELAY.as_secs_f32());
            let n = history.back().unwrap().0;
            let past = shown - n.time as f32 / 1000.0;
            if past > 0.0 {
                let truth = path(shown);
                let straight = [n.pos[0] + n.velocity[0] * past, n.pos[1] + n.velocity[1] * past];
                let trim = steady(&mut kept, &history, now);
                let curved = sample_at(&history, now, lead, trim).unwrap().pos;
                for (sum, p) in sums.iter_mut().zip([straight, [curved[0], curved[1]]]) {
                    let e = (p[0] - truth[0]).hypot(p[1] - truth[1]);
                    *sum = (sum.0 + e, sum.1.max(e));
                }
                count += 1.0;
            }
            ms += 17;
        }
        sums.map(|(total, worst)| (total / count, worst))
    }

    #[test]
    fn carries_a_car_round_a_bend() {
        let [straight, curved] = errors(|t| [20.0 * (t * 0.75).cos(), 20.0 * (t * 0.75).sin()], 8.0, 0.225);
        println!("bend: straight {straight:?}, curved {curved:?}");
        assert!(curved.0 < straight.0 * 0.4);
    }

    /// `SIXM_PATH=<a recorded drive's csv>`.
    #[test]
    fn carries_a_recorded_drive() {
        let Ok(file) = std::env::var("SIXM_PATH") else { return };
        let points: Vec<[f32; 3]> = std::fs::read_to_string(file)
            .unwrap()
            .lines()
            .filter(|l| !l.starts_with('#'))
            .map(|l| {
                let f: Vec<f32> = l.split(',').take(3).map(|v| v.parse().unwrap()).collect();
                [f[0] / 1000.0, f[1], f[2]]
            })
            .collect();
        let path = |t: f32| {
            let i = points.partition_point(|p| p[0] <= t).clamp(1, points.len() - 1);
            let (a, b) = (points[i - 1], points[i]);
            let k = ((t - a[0]) / (b[0] - a[0]).max(0.001)).clamp(0.0, 1.0);
            [a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
        };
        for delay in [0.1, 0.225] {
            let [straight, curved] = errors(path, points.last().unwrap()[0] - 0.5, delay);
            println!("drive, {delay} s one way: straight {straight:?}, curved {curved:?}");
            for jitter in [20, 60] {
                let [straight, curved] = errors_jittery(path, points.last().unwrap()[0] - 0.5, delay, jitter);
                println!("drive, {delay} s one way, +-{jitter} ms and loss: straight {straight:?}, curved {curved:?}");
            }
        }
    }
}
