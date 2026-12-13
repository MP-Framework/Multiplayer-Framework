//! What somebody holds in the hand (a bottle, a cup), seen by the others.
//!
//! Off unless both sides ask for it (`mod sixm held on`, the server's
//! `--held`). Our own item is read from the game and told to the server as a
//! model and the bone it hangs on. For the others' items this game makes the
//! same object and hangs it on that bone of their copy.
//!
//! CREATE_OBJECT never says what it made. So each request gets a place of its
//! own above the copy, empty before, and what is found there with that model
//! and belongs to us is the one: the rule our cars and people use too.
use larp_mod_api::{Args, Guid, Mod, Vector3, game, natives as n};
use larp_net::proto::{Place, Prop, Slot, ThingAction};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static OFFER: AtomicBool = AtomicBool::new(false);
pub fn enabled() -> bool { OFFER.load(Ordering::Relaxed) }

const EVERY: Duration = Duration::from_millis(100);
/// Things made at once, and how far away a holder may be (m).
const MOST: usize = 24;
const NEAR: f32 = 60.0;
/// Where a new one is made: this far above the copy, each slot apart.
const ABOVE: f32 = 20.0;
const APART: f32 = 3.0;
const LOADS_WITHIN: Duration = Duration::from_secs(10);
const FOUND_WITHIN: Duration = Duration::from_secs(12);
/// The longest side a thing in a hand may have (m): nobody sends a house.
const LONGEST: f32 = 1.5;
/// An own item counts once it was the same for this long.
const STEADY: Duration = Duration::from_millis(250);
/// Further from every bone than this, it isn't in the hand (m).
const IN_HAND: f32 = 0.35;
/// Tags of the right hand in games of this family, for `held try`.
const HAND_TAGS: [i32; 3] = [22798, 57005, 28422];

/// One thing on one copy: another revision or another body is another thing.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Key { id: u64, rev: u64, ped: Guid }

#[derive(Clone, Copy, PartialEq, Debug)]
struct Want { key: Key, prop: Prop, away: f32 }

#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    Load,
    Find(Vector3),
    Hold(Guid),
    /// Given up: nothing more until the thing or the body changes.
    Rest(&'static str),
}

struct Row { want: Want, slot: usize, stage: Stage, since: Instant, again: u8 }

/// Our own item: what was seen last, and since when.
struct Own { item: Guid, model: u64, since: Instant, prop: Option<Prop> }

struct State { rows: Vec<Row>, own: Option<Own>, asked: Option<Instant>, next: Option<Instant>, trial: Option<(Prop, Instant)> }
impl State { const fn new() -> Self { State { rows: Vec::new(), own: None, asked: None, next: None, trial: None } } }

// Taken out while natives run: never a lock across one.
static STATE: Mutex<State> = Mutex::new(State::new());
fn take() -> State { std::mem::replace(&mut *STATE.lock().unwrap_or_else(|e| e.into_inner()), State::new()) }
fn put(s: State) { *STATE.lock().unwrap_or_else(|e| e.into_inner()) = s; }

pub fn command(m: &Mod, words: &[&str]) -> Result<String, String> {
    match words {
        ["on"] | ["off"] => {
            if crate::net::has_client() { return Err("Disconnect first, then switch it.".into()); }
            OFFER.store(words[0] == "on", Ordering::Relaxed);
        }
        ["inspect"] => return inspect(m).ok_or("Nothing in the hand, or it couldn't be read.".into()),
        ["try", model, rest @ ..] => {
            let model = u64::from_str_radix(model.trim_start_matches("0x"), 16).map_err(|_| "The model as hex, please.")?;
            let me = crate::things::player(m).ok_or("Not while loading or dead.")?;
            let bone = match rest {
                [] => HAND_TAGS.iter().find_map(|&t| bone_by_tag(m, me, t)).ok_or("No known hand bone; give a bone number.")?,
                [b] => b.parse().map_err(|_| "The bone as a number, please.")?,
                _ => return Err("held try <model> [bone]".into()),
            };
            let prop = Prop { model, bone, offset: None, rotation: None };
            if !prop.bounded() { return Err("Not a model and bone that can be shown.".into()); }
            let mut s = take();
            s.trial = Some((prop, Instant::now() + Duration::from_secs(20)));
            put(s);
            return Ok(format!("In your hand for 20 seconds: {model:016x} on bone {bone}"));
        }
        [] => {}
        _ => return Err("held [on|off|inspect|try <model> [bone]]".into()),
    }
    let s = take();
    let mut line = format!("held items: {}", if enabled() { "on" } else { "off" });
    if let Some(on) = crate::net::with_client(|c| c.with_view(|v| v.things_enabled)) {
        line.push_str(if on { ", the server has it on" } else { ", the server has it off" });
    }
    if let Some(p) = s.own.as_ref().and_then(|o| o.prop) {
        line.push_str(&format!("\nours: {:016x} bone {}", p.model, p.bone));
    }
    for r in &s.rows {
        line.push_str(&format!("\n{}: {:016x} bone {} {:?}", r.slot, r.want.prop.model, r.want.prop.bone, r.stage));
    }
    put(s);
    Ok(line)
}

fn bone_by_tag(m: &Mod, ped: Guid, tag: i32) -> Option<u16> {
    let i = m.call(n::GET_PED_BONE_INDEX, &Args::new().guid(ped).int(tag))?.int();
    u16::try_from(i).ok().filter(|&b| usize::from(b) < crate::pose::bone_count(ped).unwrap_or(0))
}

/// The bone `item` hangs nearest to, and how far off (m).
fn nearest_bone(m: &Mod, ped: Guid, item: Guid) -> Option<(u16, f32)> {
    let at = game::coords(m, item)?;
    let mut best: Option<(u16, f32)> = None;
    for b in 0..crate::pose::bone_count(ped)? {
        let Some(p) = m.call(n::GET_WORLD_POSITION_OF_ENTITY_BONE, &Args::new().guid(ped).int(b as i32)).map(|r| r.vector()) else { continue };
        let d = p.distance(at);
        if d.is_finite() && best.is_none_or(|(_, was)| d < was) { best = Some((b as u16, d)); }
    }
    best
}

/// What our player holds: the item in use, else the first thing carried.
/// Not the weapon (it has its own way) and not a hat that fell off.
fn in_hand(m: &Mod, ped: Guid) -> Option<(Guid, u64)> {
    let who = Args::new().guid(ped);
    let used = m.call(n::_GET_ITEM_INTERACTION_ENTITY_FROM_PED, &Args::new().guid(ped).int(0))?.guid();
    let item = if used.is_some() { used } else { m.call(n::_GET_FIRST_ENTITY_PED_IS_CARRYING, &who)?.guid() };
    if !item.is_some() || !crate::world::exists(m, item) { return None; }
    let a = Args::new().guid(item);
    if m.call(n::GET_ENTITY_TYPE, &a)?.int() != 3 || m.call(n::GET_ENTITY_ATTACHED_TO, &a)?.guid() != ped { return None; }
    if m.call(n::_GET_PED_LAST_DROPPED_HAT, &who)?.guid() == item { return None; }
    if m.call(n::GET_CURRENT_PED_WEAPON_ENTITY_INDEX, &Args::new().guid(ped).int(0)).is_some_and(|r| r.guid() == item) { return None; }
    let model = crate::world::model_of(m, item).filter(|&v| v != 0)?;
    holdable(m, model).then_some((item, model))
}

/// An object, and small enough for a hand. The model may come from anybody.
fn holdable(m: &Mod, model: u64) -> bool {
    let one = Args::new().u64(model);
    let is = |h: u64| m.call(h, &one).map(|r| r.bool());
    if !crate::world::model_valid(m, model) || is(n::IS_MODEL_A_PED) != Some(false) || is(n::IS_MODEL_A_VEHICLE) != Some(false) { return false; }
    // Room for a vector in any of the ways the game stores one.
    let (mut min, mut max) = ([0f32; 8], [0f32; 8]);
    let args = Args::new().u64(model).ptr(min.as_mut_ptr()).ptr(max.as_mut_ptr());
    let v = |a: [f32; 8]| Vector3::new(a[0], a[1], a[2]);
    m.call(n::GET_MODEL_DIMENSIONS, &args).is_some() && small(v(min), v(max))
}

fn small(min: Vector3, max: Vector3) -> bool {
    let sides = [max.x - min.x, max.y - min.y, max.z - min.z];
    sides.iter().all(|s| s.is_finite() && (0.0..=LONGEST).contains(s)) && sides.iter().any(|&s| s > 0.0)
}

/// The object with `model` at the place of a request.
fn at_spot(m: &Mod, spot: Vector3, model: u64) -> Option<Guid> {
    let args = Args::new().vector(spot).float(1.0).u64(model).bool(false).bool(false).bool(false);
    m.call(n::GET_CLOSEST_OBJECT_OF_TYPE, &args).map(|r| r.guid()).filter(|g| g.is_some())
}

/// Surely the one we asked for there: ours, this model, an object, loose.
fn made_here(m: &Mod, spot: Vector3, model: u64) -> Option<Guid> {
    let g = at_spot(m, spot, model)?;
    let a = Args::new().guid(g);
    (ours(m, g, model) && m.call(n::GET_ENTITY_ATTACHED_TO, &a)?.guid() == Guid::NONE
        && game::coords(m, g)?.distance(spot) <= 1.0).then_some(g)
}

fn ours(m: &Mod, g: Guid, model: u64) -> bool {
    let a = Args::new().guid(g);
    crate::world::exists(m, g) && crate::world::model_of(m, g) == Some(model)
        && m.call(n::GET_ENTITY_TYPE, &a).is_some_and(|r| r.int() == 3)
        && m.call(n::DOES_ENTITY_BELONG_TO_THIS_SCRIPT, &Args::new().guid(g).bool(false)).is_some_and(|r| r.bool())
}

fn create(m: &Mod, spot: Vector3, model: u64) -> bool {
    // Slots as title+0x4C129C0 reads them; the last is the id box's type.
    let args = Args::new().u64(model).vector(spot).bool(false).bool(false).bool(false).bool(false).bool(false)
        .int(0).u64(0).u64(crate::world::ID_BOX);
    m.call(n::CREATE_OBJECT, &args).is_some()
}

/// Slots as title+0x3C05B90 reads them: thing, holder, bone, place, turn.
fn attach(m: &Mod, g: Guid, want: &Want) -> bool {
    let v = |a: Option<[f32; 3]>| a.map_or(Vector3::default(), |[x, y, z]| Vector3::new(x, y, z));
    m.call(n::SET_ENTITY_COLLISION, &Args::new().guid(g).bool(false).bool(false));
    let args = Args::new().guid(g).guid(want.key.ped).int(i32::from(want.prop.bone))
        .vector(v(want.prop.offset)).vector(v(want.prop.rotation))
        .bool(false).bool(false).bool(false).bool(false).int(2);
    m.call(n::ATTACH_ENTITY_TO_ENTITY, &args).is_some()
}

impl Row {
    fn go(&mut self, stage: Stage, now: Instant) { self.stage = stage; self.since = now; }

    fn give_up(&mut self, why: &'static str, now: Instant) {
        crate::stats::event(format!("ev=held_rest model={:016x} why={why}", self.want.prop.model));
        self.go(Stage::Rest(why), now);
    }

    /// The next step for a thing that should be seen. `make` is the one
    /// request this tick may send.
    fn step(&mut self, m: &Mod, now: Instant, make: &mut bool) {
        let model = self.want.prop.model;
        match self.stage {
            Stage::Rest(_) => {}
            Stage::Load => {
                if now.duration_since(self.since) > LOADS_WITHIN { return self.give_up("load", now); }
                if !holdable(m, model) { return self.give_up("model", now); }
                if crate::pose::bone_count(self.want.key.ped).is_none_or(|c| usize::from(self.want.prop.bone) >= c) { return self.give_up("bone", now); }
                if !*make || !crate::world::load_model(m, model) { return; }
                let Some(p) = game::coords(m, self.want.key.ped) else { return };
                let spot = Vector3::new(p.x + APART * self.slot as f32, p.y, p.z + ABOVE);
                // Something like it there already: wait for another place.
                if at_spot(m, spot, model).is_some() { return; }
                *make = false;
                if create(m, spot, model) { self.go(Stage::Find(spot), now); } else { self.give_up("create", now); }
            }
            Stage::Find(spot) => {
                if let Some(g) = made_here(m, spot, model) {
                    if attach(m, g, &self.want) { self.go(Stage::Hold(g), now); } else { remove(m, g, model); self.give_up("attach", now); }
                } else if now.duration_since(self.since) > FOUND_WITHIN { self.give_up("find", now); }
            }
            Stage::Hold(g) => {
                if now.duration_since(self.since) < Duration::from_secs(1) { return; }
                if !ours(m, g, model) {
                    self.again += 1;
                    return if self.again > 3 { self.give_up("lost", now) } else { self.go(Stage::Load, now) };
                }
                if m.call(n::GET_ENTITY_ATTACHED_TO, &Args::new().guid(g)).is_some_and(|r| r.guid() != self.want.key.ped) {
                    self.again += 1;
                    if self.again > 3 { remove(m, g, model); return self.give_up("fell", now); }
                    attach(m, g, &self.want);
                }
                self.since = now;
            }
        }
    }

    /// The next step for one that should go; true once the row is done with.
    fn leave(&mut self, m: &Mod, now: Instant) -> bool {
        let model = self.want.prop.model;
        match self.stage {
            Stage::Load | Stage::Rest(_) => true,
            Stage::Hold(g) => { remove(m, g, model); true }
            // Asked for, so it may still come: it must not stay in the sky.
            Stage::Find(spot) => match made_here(m, spot, model) {
                Some(g) => { remove(m, g, model); true }
                None => now.duration_since(self.since) > FOUND_WITHIN,
            },
        }
    }
}

fn remove(m: &Mod, g: Guid, model: u64) {
    if !ours(m, g, model) { return; }
    if m.call(n::GET_ENTITY_ATTACHED_TO, &Args::new().guid(g)).is_some_and(|r| r.guid().is_some()) {
        m.call(n::DETACH_ENTITY, &Args::new().guid(g).bool(false).bool(false));
    }
    crate::world::delete_object(m, g);
}

/// The nearest ones within reach, at most [`MOST`].
fn choose(mut all: Vec<Want>) -> Vec<Want> {
    all.retain(|w| w.away <= NEAR && w.prop.bounded() && w.key.ped.is_some());
    all.sort_by(|a, b| a.away.total_cmp(&b.away).then(a.key.id.cmp(&b.key.id)));
    all.truncate(MOST);
    all
}

/// What the server should be told about our own item, if anything.
fn tell(prop: Option<Prop>, there: Option<(u64, u64, Prop)>) -> Option<ThingAction> {
    match (prop, there) {
        (Some(p), Some((_, _, q))) if p == q => None,
        // Another thing: the old one goes first, the new one next time.
        (_, Some((id, rev, _))) => Some(ThingAction::Stow { id, rev }),
        (Some(prop), None) => Some(ThingAction::Make { prop, slot: Slot::Right }),
        (None, None) => None,
    }
}

fn own(m: &Mod, me: Guid, was: Option<Own>, now: Instant) -> Option<Own> {
    let (item, model) = in_hand(m, me)?;
    let mut o = match was {
        Some(o) if o.item == item && o.model == model => o,
        _ => Own { item, model, since: now, prop: None },
    };
    if o.prop.is_none() && now.duration_since(o.since) >= STEADY {
        // Once for each thing; one that hangs on no bone is looked at again.
        o.since = now;
        if let Some((bone, off)) = nearest_bone(m, me, item) {
            crate::stats::event(format!("ev=held_own model={model:016x} bone={bone} off={off:.3}"));
            if off <= IN_HAND { o.prop = Some(Prop { model, bone, offset: None, rotation: None }); }
            else { o.since = now + Duration::from_secs(2); }
        }
    }
    Some(o)
}

pub fn tick(m: &Mod) {
    let now = Instant::now();
    {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if !enabled() && s.rows.is_empty() && s.trial.is_none() { return; }
        if s.next.is_some_and(|t| now < t) { return; }
        s.next = Some(now + EVERY);
    }
    let mut s = take();
    s.next = Some(now + EVERY);
    let me = crate::things::player(m);
    // Who holds what, read in one go; nothing of ours is locked after it.
    let heard = crate::net::with_client(|c| c.with_view(|v| v.things_enabled.then(|| {
        let held = v.things.values().filter_map(|t| match t.place {
            Place::Attached { holder, slot } => Some((holder, slot, t.id, t.rev, t.prop)),
            Place::Loose { .. } => None,
        });
        (v.id, held.collect::<Vec<_>>())
    }))).flatten();
    let mut want = Vec::new();
    if let (Some(me), Some((id, held))) = (me, &heard) {
        let at = game::coords(m, me);
        for &(holder, _, thing, rev, prop) in held.iter().filter(|h| Some(h.0) != *id) {
            let Some(ped) = crate::puppets::ped_of(holder) else { continue };
            let (Some(a), Some(b)) = (at, game::coords(m, ped)) else { continue };
            want.push(Want { key: Key { id: thing, rev, ped }, prop, away: a.distance(b) });
        }
    }
    let mut want = choose(want);
    s.trial = s.trial.filter(|t| now < t.1);
    if let (Some(me), Some((prop, _))) = (me, s.trial) {
        // Id 0 is never the server's.
        want.push(Want { key: Key { id: 0, rev: u64::from(prop.bone), ped: me }, prop, away: 0.0 });
    }
    let same = |r: &Row, w: &Want| w.key == r.want.key && w.prop == r.want.prop;
    s.rows.retain_mut(|r| want.iter().any(|w| same(r, w)) || !r.leave(m, now));
    for &w in &want {
        if s.rows.iter().any(|r| same(r, &w)) { continue; }
        let Some(slot) = (0..=MOST).find(|i| s.rows.iter().all(|r| r.slot != *i)) else { break };
        s.rows.push(Row { want: w, slot, stage: Stage::Load, since: now, again: 0 });
    }
    let mut make = true;
    for r in &mut s.rows {
        if want.iter().any(|w| same(r, w)) { r.step(m, now, &mut make); }
    }

    // Our own.
    let had = s.own.take();
    if let Some((id, held)) = heard {
        s.own = me.and_then(|me| own(m, me, had, now));
        let there = held.iter().find(|h| Some(h.0) == id && h.1 == Slot::Right).map(|h| (h.2, h.3, h.4));
        if s.asked.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(500))
            && let Some(action) = tell(s.own.as_ref().and_then(|o| o.prop), there) {
            crate::net::with_client(|c| c.thing(action));
            s.asked = Some(now);
        }
    }
    // A command while this ran can't be: both are on the game's thread.
    put(s);
}

/// The mod goes: what we made goes with it.
pub fn stop(m: &Mod) {
    let mut s = take();
    let now = Instant::now();
    for r in &mut s.rows { r.leave(m, now); }
}

fn inspect(m:&Mod)->Option<String> {
    let ped=crate::things::player(m)?;
    let who=Args::new().guid(ped);
    let g=m.call(n::_GET_ITEM_INTERACTION_ENTITY_FROM_PED,&who.int(0))?.guid();
    let g=if g.is_some() {g} else {
        m.call(n::_GET_FIRST_ENTITY_PED_IS_CARRYING,&Args::new().guid(ped))?.guid()
    };
    if !g.is_some() || !crate::world::exists(m,g) {return None}
    let hat=m.call(n::_GET_PED_LAST_DROPPED_HAT,&Args::new().guid(ped))?.guid();
    let a=Args::new().guid(g);
    let model=crate::world::model_of(m,g).filter(|v|*v!=0)?;
    let valid=crate::world::model_validity(m,model)?;
    let entity=m.call(n::GET_ENTITY_TYPE,&a)?.0[0];
    let attached=m.call(n::GET_ENTITY_ATTACHED_TO,&a)?.guid();
    let ours=m.call(n::DOES_ENTITY_BELONG_TO_THIS_SCRIPT,&a.bool(false))?.bool();
    if crate::world::model_of(m,g)!=Some(model) {return None}
    Some(format!("model={model:016x} valid={valid} entity_type={entity} ours={ours} on_player={} last_hat={} {}",attached==ped,g==hat,
        nearest_bone(m,ped,g).map_or("bone unknown".into(),|(b,d)|format!("bone={b} distance={d:.3}"))))
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Prop = Prop { model: 7, bone: 3, offset: None, rotation: None };
    fn want(id: u64, away: f32) -> Want { Want { key: Key { id, rev: 1, ped: Guid { low: id + 1, high: 1 } }, prop: A, away } }

    #[test]
    fn the_nearest_are_shown_and_not_too_many() {
        let all = (0..40).map(|i| want(i, 59.0 - i as f32)).chain([want(90, 61.0), want(91, f32::NAN)]).collect();
        let got = choose(all);
        assert_eq!(got.len(), MOST);
        assert_eq!(got[0].key.id, 39);
        assert!(got.iter().all(|w| w.key.id < 40));
        let nobody = Want { key: Key { id: 1, rev: 1, ped: Guid::NONE }, ..want(1, 1.0) };
        assert!(choose(vec![nobody]).is_empty());
    }

    #[test]
    fn a_change_puts_the_old_away_first() {
        let b = Prop { model: 8, ..A };
        assert_eq!(tell(None, None), None);
        assert_eq!(tell(Some(A), None), Some(ThingAction::Make { prop: A, slot: Slot::Right }));
        assert_eq!(tell(Some(A), Some((5, 2, A))), None);
        assert_eq!(tell(Some(b), Some((5, 2, A))), Some(ThingAction::Stow { id: 5, rev: 2 }));
        assert_eq!(tell(None, Some((5, 2, A))), Some(ThingAction::Stow { id: 5, rev: 2 }));
    }

    #[test]
    fn only_things_for_a_hand() {
        let o = Vector3::default();
        assert!(small(Vector3::new(-0.1, -0.1, 0.0), Vector3::new(0.1, 0.1, 0.3)));
        assert!(!small(o, Vector3::new(0.1, 0.1, 12.0)));
        assert!(!small(o, o));
        assert!(!small(Vector3::new(1.0, 0.0, 0.0), o));
        assert!(!small(o, Vector3::new(f32::NAN, 0.1, 0.1)));
    }
}
