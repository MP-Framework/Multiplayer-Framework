//! Clip sync: the animation clips a player runs, and where in them, sent
//! with the pose and played on their puppet at the same point.
//!
//! A ped's animation runs in networks (class title+0x633D070) under the
//! components at its entity +0xd8/+0x1d8/+0x7d8 (network+0x98 = its
//! component; the main ones at *(*(component+0x18)+0x78) and under
//! component+0x538). A clip node's instance I (classes title+0x6677CB0 and
//! +0x668BB60) holds its network at I+0x38 and its record R at I+0x40:
//! R+0 the node's definition (whose +0x58 is the clip's key: dict id << 32
//! | clip hash, what PLAY_ENTITY_SCRIPTED_ANIM takes), R+0x30 the clip's
//! length and R+0x38/+0x3C/+0x40 the time in it. The title evaluates each
//! instance every frame through its vtable's +0x28 (title+0x4FBAE10); we
//! take that entry to see our own ped's records, and to write a puppet's
//! time right before the title uses it. A clip played on a puppet with
//! PLAY_ENTITY_SCRIPTED_ANIM runs in a network of its own under the
//! puppet's +0xd8 component and stays where its time is written, so the
//! puppet follows the sender's clock frame by frame (2026-12-12, live).
//!
//! The addresses are one build's; nothing is changed unless the vtables
//! hold what they were read from.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::Instant;

use larp_mod_api::{Args, Guid, Mod, natives};

use crate::pool;

/// The vtable entries (+0x28) of the two clip instance classes.
const SLOTS: [usize; 2] = [0x667_7CD8, 0x668_BB88];
const EVALUATE: usize = 0x4FB_AE10;
const NETWORK: usize = 0x633_D070;
/// The entity's animation components.
const COMPONENTS: [usize; 3] = [0xd8, 0x1d8, 0x7d8];
/// At most this many clips go with a pose.
pub const MOST: usize = 3;
/// A record not evaluated for this long is gone (ms).
const GONE_MS: u128 = 250;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);
/// Off until turned on (`mod sixm clips on`): a played clip may hold a
/// walking puppet back (2026-12-12), so it is tried before it is the rule.
static OFF: AtomicBool = AtomicBool::new(true);
/// Our own ped's networks: their records are kept.
static OWN: RwLock<Vec<usize>> = RwLock::new(Vec::new());
/// Our records: (record, last evaluated).
static SEEN: Mutex<Vec<(usize, Instant)>> = Mutex::new(Vec::new());

/// A puppet's clip held to its sender's time.
#[derive(Clone, Copy)]
struct Drive {
    component: usize,
    key: u64,
    time: f32,
    length: f32,
    at: Instant,
}

// A clip is part of a pose. Match its inclusive whole-millisecond lifetime.
const DRIVE_WINDOW_MS: u128 = 501;

fn driving(at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(at).as_millis() < DRIVE_WINDOW_MS
}

static DRIVE: RwLock<Vec<Drive>> = RwLock::new(Vec::new());
/// When each driven component's clip was last written (it still runs).
static WRITTEN: Mutex<Vec<(usize, Instant)>> = Mutex::new(Vec::new());

/// A clip as sent: its key, the time in it and its length (s).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    pub key: u64,
    pub time: f32,
    pub length: f32,
}

extern "system" fn evaluated(i: usize, b: usize, c: usize, d: usize) -> usize {
    // SAFETY: the title's own instance, which it is about to evaluate; its
    // network and definition are the title's and live as long as it.
    unsafe {
        let network = *((i + 0x38) as *const usize);
        let r = i + 0x40;
        if OWN.read().is_ok_and(|o| o.contains(&network))
            && let Ok(mut s) = SEEN.try_lock()
        {
            if let Some(k) = s.iter().position(|e| e.0 == r) {
                s[k].1 = Instant::now();
            } else if s.len() < 256 {
                s.push((r, Instant::now()));
            }
        }
        if let Ok(drive) = DRIVE.read()
            && !drive.is_empty()
            && network != 0
        {
            let component = *((network + 0x98) as *const usize);
            if let Some(d) = drive.iter().find(|d| d.component == component && driving(d.at, Instant::now())) {
                let def = *(r as *const usize);
                if def != 0 && *((def + 0x58) as *const u64) == d.key {
                    let mut t = d.time + d.at.elapsed().as_secs_f32();
                    if d.length > 0. {
                        t %= d.length;
                    }
                    for o in [0x38, 0x3C, 0x40] {
                        *((r + o) as *mut f32) = t;
                    }
                    if let Ok(mut w) = WRITTEN.try_lock() {
                        match w.iter_mut().find(|e| e.0 == component) {
                            Some(e) => e.1 = Instant::now(),
                            None => w.push((component, Instant::now())),
                        }
                    }
                }
            }
        }
        let f: extern "system" fn(usize, usize, usize, usize) -> usize = std::mem::transmute(ORIGINAL.load(Ordering::Acquire));
        f(i, b, c, d)
    }
}

fn hook() -> bool {
    if HOOKED.load(Ordering::Acquire) {
        return true;
    }
    let Some(base) = pool::title() else { return false };
    // SAFETY: the title's vtables, compared before they are changed.
    let ours = SLOTS.iter().all(|s| unsafe { *((base + s) as *const usize) } == base + EVALUATE);
    if !ours {
        return false;
    }
    ORIGINAL.store(base + EVALUATE, Ordering::Release);
    let to = (evaluated as *const () as usize).to_le_bytes();
    for s in SLOTS {
        pool::patch(base + s, &to);
    }
    HOOKED.store(true, Ordering::Release);
    true
}

/// Puts the vtables back (before the mod unloads).
pub fn unhook() {
    if let Ok(mut d) = DRIVE.write() {
        d.clear();
    }
    if HOOKED.swap(false, Ordering::AcqRel)
        && let Some(base) = pool::title()
    {
        let to = (base + EVALUATE).to_le_bytes();
        for s in SLOTS {
            pool::patch(base + s, &to);
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

pub fn set_on(on: bool) -> String {
    OFF.store(!on, Ordering::Release);
    if !on {
        unhook();
    }
    format!("clip sync {}", if on { "on" } else { "off" })
}

pub fn on() -> bool {
    !OFF.load(Ordering::Acquire)
}

fn read(at: usize) -> usize {
    // SAFETY: checked readable.
    if pool::readable(at, 8) { unsafe { *(at as *const usize) } } else { 0 }
}

/// `ped`'s animation networks.
fn networks(ped: Guid) -> Vec<usize> {
    let Some(base) = pool::title() else { return Vec::new() };
    pool::with_item(ped, |item| {
        let mut out = Vec::new();
        for slot in COMPONENTS {
            let component = read(item + slot);
            if component == 0 {
                continue;
            }
            let a = read(component + 0x18);
            let b = read(component + 0x538);
            for n in [read(a + 0x78), read(b + 0x78), read(b + 0xd0)] {
                if n != 0 && read(n) == base + NETWORK && read(n + 0x98) == component && !out.contains(&n) {
                    out.push(n);
                }
            }
        }
        out
    })
    .unwrap_or_default()
}

/// The component a played clip runs under (entity +0xd8).
fn main_component(ped: Guid) -> Option<usize> {
    pool::with_item(ped, |item| read(item + COMPONENTS[0])).filter(|&c| c != 0)
}

/// The clips our ped runs, the latest started first (at most `MOST`).
/// Networks are made anew often, so they are looked up each time.
pub fn own(me: Guid) -> Vec<Clip> {
    if !on() || !hook() {
        return Vec::new();
    }
    let nets = networks(me);
    if let Ok(mut o) = OWN.write() {
        *o = nets;
    }
    let records: Vec<usize> = SEEN
        .lock()
        .map(|mut s| {
            s.retain(|e| e.1.elapsed().as_millis() < GONE_MS);
            s.iter().map(|e| e.0).collect()
        })
        .unwrap_or_default();
    let mut clips: Vec<Clip> = Vec::new();
    for r in records {
        if !pool::readable(r, 0x48) {
            continue;
        }
        // SAFETY: checked readable.
        let (def, length, time) = unsafe { (*(r as *const usize), *((r + 0x30) as *const f32), *((r + 0x38) as *const f32)) };
        if !pool::readable(def, 0x60) {
            continue;
        }
        // SAFETY: checked readable.
        let key = unsafe { *((def + 0x58) as *const u64) };
        if key == 0 || !(length > 0. && length < 3600.) || !(time >= 0. && time <= length + 1.) || clips.iter().any(|c| c.key == key) {
            continue;
        }
        clips.push(Clip { key, time, length });
    }
    clips.sort_by(|a, b| a.time.total_cmp(&b.time));
    clips.truncate(MOST);
    clips
}

/// The clips on the wire: after a pose, `[key u64, time f32, length f32]`
/// each, then their count and the tag.
pub const TAG: [u8; 2] = [0x5C, 0x1C];

pub fn encode(clips: &[Clip]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 * clips.len() + 3);
    for c in clips.iter().take(MOST) {
        out.extend_from_slice(&c.key.to_le_bytes());
        out.extend_from_slice(&c.time.to_le_bytes());
        out.extend_from_slice(&c.length.to_le_bytes());
    }
    out.push(clips.len().min(MOST) as u8);
    out.extend_from_slice(&TAG);
    out
}

/// Splits `b` into what goes before the clips, and the clips.
pub fn decode(b: &[u8]) -> Option<(&[u8], Vec<Clip>)> {
    let n = b.len().checked_sub(3)?;
    if b[n + 1..] != TAG {
        return None;
    }
    let count = usize::from(b[n]);
    if count > MOST || n < 16 * count {
        return None;
    }
    let start = n - 16 * count;
    let clips = b[start..n]
        .chunks_exact(16)
        .map(|e| Clip {
            key: u64::from_le_bytes(e[..8].try_into().unwrap_or_default()),
            time: f32::from_le_bytes(e[8..12].try_into().unwrap_or_default()),
            length: f32::from_le_bytes(e[12..16].try_into().unwrap_or_default()),
        })
        .filter(|c| c.key != 0 && c.length.is_finite() && c.time.is_finite() && c.length > 0. && c.length < 3600.)
        .collect();
    Some((&b[..start], clips))
}

/// What each puppet plays: its clip's key, when it was asked to play, the
/// blocks the title may still read.
struct Playing {
    key: u64,
    at: Instant,
    blocks: Vec<Box<[u8; 0x200]>>,
    puppet: Guid,
    /// The last time the sender's clips came.
    fed: Instant,
}

static PLAYING: Mutex<Option<HashMap<u32, Playing>>> = Mutex::new(None);

/// Plays `clips[0]` on `puppet` (player `id`) and holds it to the sender's
/// time, from when the pose came (`at`). No clips: the puppet's own again.
pub fn drive(m: &Mod, id: u32, puppet: Guid, clips: &[Clip], at: Instant) {
    // Off with nothing left to end: no lookups at all.
    if !on() && PLAYING.lock().map(|p| p.as_ref().is_none_or(|p| p.is_empty())).unwrap_or(true) {
        return;
    }
    let Some(component) = main_component(puppet) else { return };
    let mut playing = PLAYING.lock().unwrap_or_else(|e| e.into_inner());
    let playing = playing.get_or_insert_with(HashMap::new);
    let Some(c) = clips.first().copied().filter(|_| on()) else {
        if let Ok(mut d) = DRIVE.write() {
            d.retain(|d| d.component != component);
        }
        // What we played ends; the puppet's own animation comes back.
        if let Some(p) = playing.remove(&id)
            && p.key != 0
        {
            crate::world::end_tasks(m, puppet);
        }
        return;
    };
    if !hook() {
        return;
    }
    let p = playing.entry(id).or_insert(Playing { key: 0, at: Instant::now(), blocks: Vec::new(), puppet, fed: Instant::now() });
    p.puppet = puppet;
    p.fed = Instant::now();
    // The title gave the clip up (the puppet was tasked anew): play again.
    let running = WRITTEN.lock().ok().and_then(|w| w.iter().find(|e| e.0 == component).map(|e| e.1.elapsed().as_millis() < 500)).unwrap_or(false);
    if p.key != c.key || (!running && p.at.elapsed().as_millis() > 1000) {
        let dict = (c.key >> 32) as u32;
        let clip = c.key as u32;
        m.call(natives::REQUEST_ANIM_DICT, &Args::new().hash(dict));
        if m.call(natives::HAS_ANIM_DICT_LOADED, &Args::new().hash(dict)).is_some_and(|r| r.bool()) {
            let mut block = Box::new([0u8; 0x200]);
            block[8..12].copy_from_slice(&dict.to_le_bytes());
            block[12..16].copy_from_slice(&clip.to_le_bytes());
            block[0x18..0x1C].copy_from_slice(&1f32.to_le_bytes());
            block[0x1C..0x20].copy_from_slice(&1f32.to_le_bytes());
            block[0x28..0x2C].copy_from_slice(&u32::MAX.to_le_bytes());
            block[0x38..0x3C].copy_from_slice(&0x4000u32.to_le_bytes());
            m.call(natives::PLAY_ENTITY_SCRIPTED_ANIM, &Args::new().guid(puppet).u64(block.as_ptr() as u64));
            // Kept a while: the task may read the block after the call.
            p.blocks.push(block);
            if p.blocks.len() > 4 {
                p.blocks.remove(0);
            }
            p.key = c.key;
            p.at = Instant::now();
        }
    }
    if let Ok(mut d) = DRIVE.write() {
        d.retain(|d| d.component != component);
        d.push(Drive { component, key: c.key, time: c.time, length: c.length, at });
    }
}

// Mirror the lookup windows. Old component addresses otherwise survive
// every departure and are scanned again on each later clip.
fn expire<T>(items: &mut Vec<T>, now: Instant, ms: u128, at: impl Fn(&T) -> Instant) {
    items.retain(|entry| now.saturating_duration_since(at(entry)).as_millis() < ms);
}

/// Ends the clips of puppets whose sender's clips stopped coming.
pub fn tidy(m: &Mod) {
    // Do not hold either lock while taking the other.
    let now = Instant::now();
    if let Ok(mut d) = DRIVE.try_write() {
        expire(&mut d, now, DRIVE_WINDOW_MS, |d| d.at);
    }
    if let Ok(mut w) = WRITTEN.try_lock() {
        expire(&mut w, now, 500, |w| w.1);
    }
    let ended: Vec<Playing> = {
        let mut playing = PLAYING.lock().unwrap_or_else(|e| e.into_inner());
        let Some(playing) = playing.as_mut() else { return };
        let gone: Vec<u32> = playing.iter().filter(|(_, p)| p.fed.elapsed().as_millis() > 1000).map(|(id, _)| *id).collect();
        gone.into_iter().filter_map(|id| playing.remove(&id)).collect()
    };
    for p in ended {
        if p.key != 0 {
            crate::world::end_tasks(m, p.puppet);
        }
    }
}

pub fn report() -> String {
    let drive = DRIVE.read().map(|d| d.iter().filter(|d| driving(d.at, Instant::now())).count()).unwrap_or(0);
    let own = SEEN.lock().map(|s| s.iter().filter(|e| e.1.elapsed().as_millis() < GONE_MS).count()).unwrap_or(0);
    format!("clip sync {}; hooked {}; {own} own clip records; {drive} puppets driven", if on() { "on" } else { "off" }, HOOKED.load(Ordering::Acquire))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_time_stops_with_the_pose() {
        let at = Instant::now();
        assert!(driving(at, at + std::time::Duration::from_millis(500)));
        assert!(!driving(at, at + std::time::Duration::from_millis(501)));
    }

    #[test]
    fn component_history_stops_at_each_lookup_boundary() {
        use std::time::Duration;
        let at = Instant::now();
        for ms in [500_u64, DRIVE_WINDOW_MS as u64] {
            let mut entries = vec![(1, at), (2, at + Duration::from_millis(1))];
            expire(&mut entries, at + Duration::from_millis(ms), ms.into(), |e| e.1);
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].0, 2);
        }
    }

    #[test]
    fn clips_round_trip_after_a_body() {
        let clips = [Clip { key: 0x72a8_1d99_1e52_b99a, time: 1.5, length: 46.3 }, Clip { key: 7, time: 0., length: 1. }];
        let mut b = vec![9u8, 8, 7];
        b.extend(encode(&clips));
        let (body, got) = decode(&b).unwrap();
        assert_eq!(body, &[9, 8, 7]);
        assert_eq!(got, clips);
    }

    #[test]
    fn a_body_without_clips_is_not_split() {
        assert!(decode(&[1, 2, 3, 4]).is_none());
        assert!(decode(&[0x5C, 0x1C]).is_none());
        // A tag with a count the body cannot hold.
        assert!(decode(&[2, 0x5C, 0x1C]).is_none());
    }
}
