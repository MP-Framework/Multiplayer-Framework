//! Other players' body poses: what their game draws, drawn on their puppet.
//!
//! Every animation (walking, a shot's flinch, a fall, a gesture) ends in the
//! same place: the title builds each ped's bones in model space
//! (title+0x4DA5740, `(skeleton, animation pose, out)`). We read our own
//! ped's result and send the rotations of the bones that move; on a puppet's
//! skeleton we run after that function and put them in. The other bones
//! (face, hair, clothes) keep their own place on the bone they hang from.
//!
//! The addresses are one build's; nothing is touched unless the code there
//! is the code they were read from.
//!
//! Each pose names its rig: the sender's model, the skeleton's shared bone
//! count and a print of those bones' parents. A puppet takes it only when its
//! own model and skeleton are the same; otherwise it keeps the game's own
//! animation. (Protocol 11 poses had no rig identity and were turned off on
//! 2026-12-10; docs/animation/06-replication.md.) The world place stays the
//! movement stream's: only bones against the ped are written.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use larp_mod_api::{Guid, Mod};
use larp_net::{Client, View};

use crate::{pool, puppets};

const MAGIC: [u8; 4] = *b"SXR2";
const MAX_SHARED: usize = 4095;
type Local = ([f32; 4], [f32; 4]);
const HEADER: usize = 4 + 8 + 2 + 4;
/// No pose is sent with nobody this close (m).
const AUDIENCE_M: f32 = 300.0;
const EVERY_MS: u128 = 45;
/// A pose older than this is dropped: the puppet animates itself again.
const STALE_MS: u128 = 500;

const COMPOSE: usize = 0x4DA_5740;
/// The 19 bytes moved to the trampoline: eight pushes and `sub rsp, 128h`.
const ENTRY: [u8; 19] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x28, 0x01, 0x00, 0x00];

/// A bone's transform: rotation (x, y, z, w), position, scale.
#[repr(C)]
#[derive(Clone, Copy)]
struct Bone {
    q: [f32; 4],
    t: [f32; 4],
    s: [f32; 4],
}

fn mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

fn conj(q: [f32; 4]) -> [f32; 4] {
    [-q[0], -q[1], -q[2], q[3]]
}

fn turn(q: [f32; 4], v: [f32; 4]) -> [f32; 4] {
    let r = mul(mul(q, [v[0], v[1], v[2], 0.0]), conj(q));
    [r[0], r[1], r[2], v[3]]
}

/// `child` against `parent`: (rotation, place).
fn local(parent: &Bone, child: &Bone) -> ([f32; 4], [f32; 4]) {
    let back = conj(parent.q);
    let d = [child.t[0] - parent.t[0], child.t[1] - parent.t[1], child.t[2] - parent.t[2], child.t[3]];
    (mul(back, child.q), turn(back, d))
}

/// The largest part left out (it follows from the other three), 15 bits
/// each for them.
fn pack_quat(q: [f32; 4]) -> [u8; 6] {
    let big = (0..4).max_by(|&a, &b| q[a].abs().total_cmp(&q[b].abs())).unwrap_or(3);
    let sign = if q[big] < 0.0 { -1.0 } else { 1.0 };
    let mut bits = big as u64;
    for (k, i) in (0..4).filter(|&i| i != big).enumerate() {
        let v = (q[i] * sign * std::f32::consts::SQRT_2).clamp(-1.0, 1.0);
        bits |= (((v + 1.0) * 16383.0).round() as u64) << (2 + 15 * k);
    }
    let b = bits.to_le_bytes();
    [b[0], b[1], b[2], b[3], b[4], b[5]]
}

fn unpack_quat(p: &[u8]) -> [f32; 4] {
    let mut b = [0u8; 8];
    b[..6].copy_from_slice(&p[..6]);
    let bits = u64::from_le_bytes(b);
    let big = (bits & 3) as usize;
    let mut q = [0.0f32; 4];
    let mut sum = 0.0;
    for (k, i) in (0..4).filter(|&i| i != big).enumerate() {
        let v = (((bits >> (2 + 15 * k)) & 0x7FFF) as f32 / 16383.0 - 1.0) / std::f32::consts::SQRT_2;
        q[i] = v;
        sum += v * v;
    }
    q[big] = (1.0 - sum).max(0.0).sqrt();
    q
}

struct Pose {
    q: Vec<Option<[f32; 4]>>,
    t: Vec<(usize, [f32; 3])>,
    /// Per bone, how many poses ago its turn was sent (0: in this one). A
    /// sender sends a rotating share of the minor bones each time (see
    /// [`turns_to_send`]); the receiver holds each for a few poses. Empty:
    /// every bone with a turn is fresh.
    age: Vec<u8>,
}

/// Poses a held bone turn lasts: longer than a full rotation of the minor
/// bones (a few poses), shorter than a stale pose.
const HOLD_POSES: u8 = 12;
/// Whether our clothes went out non-empty (crate::net). Only then are the
/// minor bones rotated in: many are garment bones, shaped by what is worn,
/// and on a puppet in other clothes they cropped and tore its shirt
/// (2026-12-12, a puppet in a T-shirt posed by a tank top).
pub static LOOK_SENT: AtomicBool = AtomicBool::new(false);

impl Pose {
    /// This pose with the bones it lacks taken from `before`, where those
    /// were sent recently enough.
    fn held_over(mut self, before: &Pose) -> Pose {
        if before.q.len() != self.q.len() {
            return self;
        }
        self.age = self.q.iter().map(|q| if q.is_some() { 0 } else { u8::MAX }).collect();
        for i in 0..self.q.len() {
            if self.q[i].is_some() { continue }
            let was = before.age.get(i).copied().unwrap_or(0);
            if let Some(q) = before.q[i] && was < HOLD_POSES {
                self.q[i] = Some(q);
                self.age[i] = was + 1;
            }
        }
        self
    }
}

impl Pose {
    fn rotation(&self, from: &Pose, i: usize, t: f32) -> Option<[f32; 4]> {
        self.q[i].map(|b| from.q[i].map_or(b, |a| blend_rotation(a, b, t)))
    }

    fn position(&self, from: &Pose, i: usize, t: f32) -> Option<[f32; 3]> {
        let b = self.t.iter().find(|v| v.0 == i)?.1;
        Some(from.t.iter().find(|v| v.0 == i).map_or(b, |(_, a)| {
            std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
        }))
    }
}

fn unpack(b: &[u8], shared: usize) -> Option<Pose> {
    if !(1..=MAX_SHARED).contains(&shared) || HEADER + b.len() > larp_net::MAX_POSE { return None }
    let mask = b.get(..shared.div_ceil(8))?;
    if shared % 8 != 0 && mask.last()? >> (shared % 8) != 0 { return None }
    let mut cursor = mask.len();
    let mut q = vec![None; shared];
    for (i, slot) in q.iter_mut().enumerate() {
        if mask[i / 8] & (1 << (i % 8)) != 0 {
            *slot = Some(unpack_quat(b.get(cursor..cursor + 6)?));
            cursor += 6;
        } else if i < 4 { return None }
    }
    let count = usize::from(*b.get(cursor)?);
    cursor += 1;
    if count > 6 || b.len() != cursor + 8 * count { return None }
    let mut t = Vec::with_capacity(count);
    for entry in b[cursor..].chunks_exact(8) {
        let i = usize::from(u16::from_le_bytes([entry[0], entry[1]]));
        if i >= shared || t.iter().any(|&(j, _)| j == i) { return None }
        t.push((i, std::array::from_fn(|k| f32::from(i16::from_le_bytes([entry[2+2*k], entry[3+2*k]])) * 0.001)));
    }
    if !(0..shared.min(2)).all(|i| t.iter().any(|v| v.0 == i)) { return None }
    Some(Pose { q, t, age: Vec::new() })
}

/// What a puppet's skeleton is to show: the pose before and the newest, to
/// move between.
#[derive(Clone)]
struct Target {
    /// A player's id, or a shared NPC's object id when `npc`.
    player: u32,
    npc: bool,
    rig: (u64, usize, u32),
    started: Instant,
    seq: u32,
    from: Arc<Pose>,
    to: Arc<Pose>,
    at: Instant,
    gap: f32,
}

fn blend_rotation(a: [f32;4], b: [f32;4], t: f32) -> [f32;4] {
    let side = if (0..4).map(|k| a[k] * b[k]).sum::<f32>() < 0.0 { -1.0 } else { 1.0 };
    let mix: [f32; 4] = std::array::from_fn(|k| a[k] * side * (1.0 - t) + b[k] * t);
    let n = mix.iter().map(|v| v*v).sum::<f32>().sqrt();
    if n > 0.001 { mix.map(|v| v/n) } else { b }
}

impl Target {
    fn progress(&self, now: Instant) -> f32 {
        (now.saturating_duration_since(self.started).as_secs_f32() / self.gap).clamp(0.0, 1.0)
    }

    // A newer packet can arrive before our last transition is finished. Start
    // from what the renderer was actually showing, not the old packet endpoint.
    fn displayed(&self, now: Instant) -> Arc<Pose> {
        let t = self.progress(now);
        if t >= 1.0 { return self.to.clone(); }
        Arc::new(Pose {
            age: self.to.age.clone(),
            q: (0..self.to.q.len()).map(|i| self.to.rotation(&self.from, i, t)).collect(),
            t: self.to.t.iter().filter_map(|&(i, _)| Some((i, self.to.position(&self.from, i, t)?))).collect(),
        })
    }
}

static TARGETS: RwLock<Option<HashMap<usize, Target>>> = RwLock::new(None);
/// Set once and kept: threads in the hook go on through it.
static TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);
static APPLIED: AtomicUsize = AtomicUsize::new(0);

/// A skeleton's buffer, shared bone count and bone count.
///
/// # Safety
/// `skeleton` is a live one of the title's.
unsafe fn shape(skeleton: usize) -> Option<(usize, usize, usize)> {
    // SAFETY: by the caller's contract; the layout of title+0x4FB4F10.
    unsafe {
        let buffer = *(skeleton as *const usize);
        let shared = *((skeleton + 0x1D0) as *const u32) as usize;
        let n = *((skeleton + 0x1D8) as *const u32) as usize;
        (buffer != 0 && shared <= n && n < 4096).then_some((buffer, shared, n))
    }
}

/// Bone `i`'s parent (title+0x4DA5A50), -1 for none.
///
/// # Safety
/// As [`shape`], with `i` below its bone count.
unsafe fn parent(skeleton: usize, shared: usize, i: usize) -> Option<usize> {
    // SAFETY: by the caller's contract.
    let p = unsafe {
        if i < shared {
            let table = *((*((skeleton + 0x18) as *const usize) + 0x40) as *const *const i16);
            *table.add(i)
        } else {
            *(*((skeleton + 0x198) as *const *const i16)).add(i - shared)
        }
    };
    usize::try_from(p).ok().filter(|&p| p < i)
}

thread_local! {
    static OWN: std::cell::RefCell<Vec<Bone>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A print of a skeleton's shared bones' parents (FNV-1a), with their count.
///
/// # Safety
/// As [`shape`].
unsafe fn rig_print(skeleton: usize, shared: usize) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    let mut eat = |b: u8| { h ^= u32::from(b); h = h.wrapping_mul(0x0100_0193); };
    for b in (shared as u32).to_le_bytes() { eat(b); }
    for i in 0..shared {
        // SAFETY: by the caller's contract, `i` below the bone count.
        let p = unsafe { parent(skeleton, shared, i) }.map_or(u16::MAX, |p| p as u16);
        for b in p.to_le_bytes() { eat(b); }
    }
    h
}

/// A skeleton's rig: shared bone count and print.
fn rig_of(ped: Guid) -> Option<(usize, u32)> {
    pool::with_skeleton(ped, |skeleton| {
        // SAFETY: a live ped's skeleton, under the native lock.
        unsafe {
            let (_, shared, _) = shape(skeleton)?;
            Some((shared, rig_print(skeleton, shared)))
        }
    })?
}

/// A pose on the wire: the header and the bones.
fn wire(model: u64, shared: usize, print: u32, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER + body.len());
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&model.to_le_bytes());
    out.extend_from_slice(&(shared as u16).to_le_bytes());
    out.extend_from_slice(&print.to_le_bytes());
    out.extend_from_slice(body);
    out
}

/// `(model, shared, print, bones)` of a pose on the wire.
fn unwire(b: &[u8]) -> Option<(u64, usize, u32, &[u8])> {
    if b.len() < HEADER || b.len() > larp_net::MAX_POSE || b[..4] != MAGIC {
        return None;
    }
    let model = u64::from_le_bytes(b[4..12].try_into().ok()?);
    let shared = usize::from(u16::from_le_bytes(b[12..14].try_into().ok()?));
    let print = u32::from_le_bytes(b[14..18].try_into().ok()?);
    Some((model, shared, print, &b[HEADER..]))
}

/// Whether a pose of rig `(model, shared, print)` may go on `ped`.
fn same_rig(m: &Mod, ped: Guid, model: u64, shared: usize, print: u32) -> bool {
    crate::world::model_of(m, ped) == Some(model) && rig_of(ped) == Some((shared, print))
}

/// Puts `target`'s pose on the skeleton the title just built.
///
/// # Safety
/// `skeleton` is the one the title is building on this thread.
unsafe fn put(skeleton: usize, target: &Target) {
    // SAFETY: by the caller's contract; model space starts 48 * (n + 1) in.
    unsafe {
        let Some((buffer, shared, n)) = shape(skeleton) else { return };
        if shared != target.rig.1 || rig_print(skeleton, shared) != target.rig.2 {
            return;
        }
        let bones = std::slice::from_raw_parts_mut((buffer + 48 * (n + 1)) as *mut Bone, n);
        // The buffer starts with each bone's place under its parent (checked
        // live: it matches the model-space bones to 6° over 59), what they
        // were composed from. Written too, for what reads it. Cloth does
        // not: a puppet kneeling while its own animation stands still wears
        // its shirt where the standing body would be (2026-12-12).
        let locals = std::slice::from_raw_parts_mut(buffer as *mut Bone, n);
        let t = target.progress(Instant::now());
        OWN.with_borrow_mut(|own| {
            own.clear();
            own.extend_from_slice(bones);
            for i in 0..n {
                let rot = (i < shared).then(|| target.to.rotation(&target.from, i, t)).flatten();
                let pos = target.to.position(&target.from, i, t);
                let p = parent(skeleton, shared, i);
                let (mut q, mut at) = match p {
                    Some(p) => local(&own[p], &own[i]),
                    None => (own[i].q, own[i].t),
                };
                if let Some(r) = rot { q = r; locals[i].q = r }
                if let Some(v) = pos { at[..3].copy_from_slice(&v); locals[i].t[..3].copy_from_slice(&v) }
                match p {
                    Some(p) => {
                        let moved = turn(bones[p].q, at);
                        bones[i].q = mul(bones[p].q, q);
                        bones[i].t = [bones[p].t[0] + moved[0], bones[p].t[1] + moved[1], bones[p].t[2] + moved[2], own[i].t[3]];
                    }
                    None => {
                        bones[i].q = q;
                        bones[i].t = at;
                    }
                }
            }
        });
        APPLIED.fetch_add(1, Ordering::Relaxed);
    }
}

type Compose = extern "system" fn(usize, usize, usize, usize) -> usize;

extern "system" fn hooked(skeleton: usize, b: usize, c: usize, d: usize) -> usize {
    // SAFETY: set before the entry was patched; runs the moved bytes and
    // goes on in the title.
    let compose: Compose = unsafe { std::mem::transmute(TRAMPOLINE.load(Ordering::Acquire)) };
    let result = compose(skeleton, b, c, d);
    let target = TARGETS.read().ok().and_then(|t| t.as_ref()?.get(&skeleton).cloned());
    if let Some(target) = target.filter(|t| t.at.elapsed().as_millis() <= STALE_MS) {
        // SAFETY: the skeleton the title was just given.
        unsafe { put(skeleton, &target) };
    }
    result
}

fn jump(to: usize) -> [u8; 14] {
    let mut j = [0xFF, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    j[6..].copy_from_slice(&to.to_le_bytes());
    j
}

fn hook() -> bool {
    if HOOKED.load(Ordering::Acquire) {
        return true;
    }
    let Some(base) = pool::title() else { return false };
    let at = base + COMPOSE;
    // SAFETY: the title's code, compared before it is moved.
    unsafe {
        if std::slice::from_raw_parts(at as *const u8, 19) != ENTRY {
            return false;
        }
        let t = pool::VirtualAlloc(std::ptr::null(), 64, 0x3000, 0x40);
        if t.is_null() {
            return false;
        }
        std::ptr::copy_nonoverlapping(ENTRY.as_ptr(), t, 19);
        std::ptr::copy_nonoverlapping(jump(at + 19).as_ptr(), t.add(19), 14);
        TRAMPOLINE.store(t as usize, Ordering::Release);
    }
    let mut patch = [0x90u8; 19];
    patch[..14].copy_from_slice(&jump(hooked as *const () as usize));
    pool::patch(at, &patch);
    HOOKED.store(true, Ordering::Release);
    true
}

/// Before the mod unloads: the title's entry as it was, and time for the
/// threads in ours to leave.
pub fn unhook() {
    if let Ok(mut t) = TARGETS.write() {
        *t = None;
    }
    if HOOKED.swap(false, Ordering::AcqRel)
        && let Some(base) = pool::title()
    {
        pool::patch(base + COMPOSE, &ENTRY);
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// Pose sharing turned off (`mod sixm poses off`), to tell its faults apart.
static OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_on(on: bool) -> String {
    OFF.store(!on, Ordering::Release);
    if !on {
        unhook();
    }
    format!("pose sharing {}", if on { "on" } else { "off" })
}

/// Our ped's pose, as it is sent.
/// One sample of a rig: its print, each shared bone's place under its
/// parent, the parents, and each bone's reach (how far its rotation moves
/// what hangs from it: the furthest bone below it, metres).
type Sample = (u32, Vec<Local>, Vec<Option<usize>>, Vec<f32>);

fn sample(me: Guid) -> Option<Sample> {
    pool::with_skeleton(me, |skeleton| {
        // SAFETY: a live ped's skeleton, under the native lock.
        unsafe {
            let (buffer, shared, n) = shape(skeleton)?;
            if shared == 0 { return None }
            let bones = std::slice::from_raw_parts((buffer + 48 * (n + 1)) as *const Bone, n);
            let parents: Vec<Option<usize>> = (0..shared).map(|i| parent(skeleton, shared, i)).collect();
            let locals = (0..shared).map(|i| match parents[i] {
                Some(p) => local(&bones[p], &bones[i]),
                None => (bones[i].q, bones[i].t),
            }).collect();
            let mut reach = vec![0f32; shared];
            for i in 0..shared {
                let mut a = parents[i];
                let mut hops = 0;
                while let Some(p) = a.filter(|_| hops < 64) {
                    let d = (0..3).map(|k| (bones[i].t[k] - bones[p].t[k]).powi(2)).sum::<f32>().sqrt();
                    if d.is_finite() { reach[p] = reach[p].max(d) }
                    a = parents[p];
                    hops += 1;
                }
            }
            Some((rig_print(skeleton, shared), locals, parents, reach))
        }
    })?
}

/// A bone shifted this much (metres) between samples has its place sent.
const SHIFTED: f32 = 0.005;

/// What our rig's bones have done, to choose those sent.
///
/// A bone that has moved stays sent, still or not: chosen by recent motion
/// alone, an arm held up to aim stopped moving, dropped out and showed the
/// puppet's own arm. Over the size cap, bones that move more of the body
/// go first (thigh before toe, spine before face): ranked by bone count
/// instead, the face's hundreds of bones beat the legs and a puppet knelt
/// while its player stood (2026-12-12).
#[derive(Default)]
struct Motion {
    previous: Vec<Local>,
    rotation: Vec<f32>,
    translation: Vec<f32>,
    shifted: Vec<bool>,
    /// How far each bone's turn moves the body (see `Sample`).
    reach: Vec<f32>,
}

impl Motion {
    fn observe(&mut self, locals: Vec<Local>, reach: &[f32]) {
        if self.previous.len() != locals.len() {
            let n = locals.len();
            self.rotation = vec![0.; n];
            self.translation = vec![0.; n];
            self.shifted = vec![false; n];
        } else {
            for (i, ((a, p), (b, q))) in self.previous.iter().zip(&locals).enumerate() {
                let dot = (0..4).map(|k| a[k] * b[k]).sum::<f32>();
                let norm = (a.iter().map(|v| v*v).sum::<f32>() * b.iter().map(|v| v*v).sum::<f32>()).sqrt();
                let angle = if norm > 0. { 2. * (dot.abs()/norm).min(1.).acos() } else { 0. };
                let dist = (0..3).map(|k| (p[k]-q[k]).powi(2)).sum::<f32>().sqrt();
                self.rotation[i] = (self.rotation[i] * 0.9).max(angle);
                self.translation[i] = (self.translation[i] * 0.9).max(dist);
                self.shifted[i] |= dist > SHIFTED;
            }
        }
        // The rig's reach, kept at its largest: a curled limb is as long.
        self.reach.resize(locals.len(), 0.);
        for (r, &now) in self.reach.iter_mut().zip(reach) { *r = r.max(now) }
        self.previous = locals;
    }
}

/// The bones to send: the first `roots` always, then those in play, at
/// most `cap`, the furthest reaching first and the most moving among equals.
fn select(in_play: &[bool], reach: &[f32], recent: &[f32], roots: usize, cap: usize) -> Vec<usize> {
    let roots = roots.min(in_play.len());
    let mut chosen: Vec<_> = (roots..in_play.len()).filter(|&i| in_play[i]).collect();
    chosen.sort_unstable_by(|&a, &b| reach[b].total_cmp(&reach[a]).then(recent[b].total_cmp(&recent[a])).then(a.cmp(&b)));
    chosen.truncate(cap.saturating_sub(roots));
    chosen.extend(0..roots);
    chosen.sort_unstable();
    chosen
}

/// A pose of at most `most` bytes (`larp_net::MAX_POSE` for a player).
/// The bone turns to send: the first `roots`, then two thirds of `cap` by
/// [`select`] (the furthest reaching and most moving), then a window of the
/// rest that moves on with `turn`, so every bone is sent every few poses
/// and the receiver holds it in between ([`Pose::held_over`]). A skeleton
/// has ~560 shared bones and a pose fits ~150 (2026-12-12): before this the
/// same ~150 went every time and the rest showed the puppet's own animation.
fn turns_to_send(reach: &[f32], recent: &[f32], roots: usize, cap: usize, turn: usize) -> Vec<usize> {
    let n = reach.len();
    if cap >= n {
        return (0..n).collect();
    }
    let mut chosen = select(&vec![true; n], reach, recent, roots, cap * 2 / 3);
    let rest: Vec<usize> = (0..n).filter(|i| chosen.binary_search(i).is_err()).collect();
    let window = cap.saturating_sub(chosen.len()).min(rest.len());
    if window > 0 {
        let start = turn.wrapping_mul(window) % rest.len();
        chosen.extend((0..window).map(|k| rest[(start + k) % rest.len()]));
        chosen.sort_unstable();
    }
    chosen
}

fn encode(model: u64, print: u32, m: &Motion, most: usize) -> Vec<u8> {
    encode_turn(model, print, m, most, None)
}

/// `turn`: None sends the same bones each time (by reach and motion).
fn encode_turn(model: u64, print: u32, m: &Motion, most: usize, turn: Option<usize>) -> Vec<u8> {
    let shared = m.previous.len();
    let placed = select(&m.shifted, &m.reach, &m.translation, 2, 6);
    let mask = shared.div_ceil(8);
    let budget = most.min(larp_net::MAX_POSE).saturating_sub(HEADER + mask + 1 + 8 * placed.len());
    // Every bone may be sent, moved or not: the puppet's own animation
    // bends what ours holds still (a knee held straight here knelt there).
    let turns = match turn {
        Some(turn) => turns_to_send(&m.reach, &m.rotation, 4, budget / 6, turn),
        None => select(&vec![true; m.reach.len()], &m.reach, &m.rotation, 4, budget / 6),
    };
    let mut body = vec![0u8; mask];
    for i in turns {
        body[i / 8] |= 1 << (i % 8);
        body.extend_from_slice(&pack_quat(m.previous[i].0));
    }
    body.push(placed.len() as u8);
    for i in placed {
        body.extend_from_slice(&(i as u16).to_le_bytes());
        for &v in &m.previous[i].1[..3] {
            body.extend_from_slice(&((v * 1000.).round() as i16).to_le_bytes());
        }
    }
    wire(model, shared, print, &body)
}

#[derive(Default)]
struct Sending {
    last: Option<Instant>,
    seq: u32,
    rigs: HashMap<u32, Motion>,
    bytes: Option<usize>,
}

static SENDING: std::sync::LazyLock<std::sync::Mutex<Sending>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(Sending::default()));

/// A shared NPC's pose: smaller and less often than a player's, and only for
/// those near another player. Ten near NPCs cost ~40 KB/s of upload.
const NPC_POSE_BYTES: usize = 400;
const NPC_EVERY_MS: u128 = 100;
const NPC_AUDIENCE_M: f32 = 60.0;
/// The most NPC poses in one round (the nearest to someone first).
const NPC_PER_ROUND: usize = 10;

#[derive(Default)]
struct NpcSending {
    last: Option<Instant>,
    /// Per NPC object: its rig's print, motion and last number sent.
    rigs: HashMap<u32, (u32, Motion, u32)>,
    sent: u64,
    /// NPCs passed over: no model, no skeleton sample.
    no_model: u64,
    no_sample: u64,
    /// NPCs not animated here (an empty pose buffer: out of view or of
    /// detail), passed over until then: each look walks the ped pool.
    resting: HashMap<u32, Instant>,
    /// The last refused sample's skeleton: None (no skeleton), or its shape.
    last_refusal: Option<String>,
    /// Last round: NPCs we run, near another player, and why none went.
    last_round: (usize, usize, &'static str),
}

static NPC_SENDING: std::sync::LazyLock<std::sync::Mutex<NpcSending>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(NpcSending::default()));

/// The poses of the NPCs we run that another player is near enough to see,
/// for their clones there (`larp_net` object poses: the server passes on
/// only the owner's, to those near the NPC).
fn send_npcs(m: &Mod, client: &Client, view: &View) {
    let mut s = NPC_SENDING.lock().unwrap_or_else(|e| e.into_inner());
    if s.last.is_some_and(|at| at.elapsed().as_millis() < NPC_EVERY_MS) {
        return;
    }
    s.last = Some(Instant::now());
    let others: Vec<[f32; 3]> = view.states.iter()
        .filter(|(id, (_, at))| Some(**id) != view.id && at.elapsed().as_secs() < 3)
        .map(|(_, (st, _))| st.pos).collect();
    let running = crate::npcs::running();
    s.rigs.retain(|id, _| running.iter().any(|(r, _)| r == id));
    s.last_round = (running.len(), 0, "no other player");
    if others.is_empty() {
        return;
    }
    let mut near: Vec<(f32, u32, Guid)> = running.into_iter().filter_map(|(id, g)| {
        let c = larp_mod_api::game::coords(m, g)?;
        let d = others.iter().map(|p| (p[0] - c.x).hypot(p[1] - c.y)).fold(f32::INFINITY, f32::min);
        (d < NPC_AUDIENCE_M).then_some((d, id, g))
    }).collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    s.last_round = (s.last_round.0, near.len(), "");
    let now = Instant::now();
    s.resting.retain(|_, until| *until > now);
    let near: Vec<_> = near.into_iter().filter(|(_, id, _)| !s.resting.contains_key(id)).collect();
    for (_, id, g) in near.into_iter().take(NPC_PER_ROUND) {
        let Some(model) = crate::world::model_of(m, g) else { s.no_model += 1; continue };
        let Some((print, locals, _, reach)) = sample(g) else {
            s.no_sample += 1;
            // SAFETY: a live ped's skeleton, under the native lock.
            let why = pool::with_skeleton(g, |sk| unsafe { shape(sk) }.map(|(b, sh, n)| (b != 0, sh, n)));
            s.last_refusal = Some(format!("{why:?}"));
            s.resting.insert(id, now + Duration::from_secs(1));
            continue
        };
        let entry = s.rigs.entry(id).or_insert_with(|| (print, Motion::default(), 0));
        if entry.0 != print {
            *entry = (print, Motion::default(), entry.2);
        }
        entry.1.observe(locals, &reach);
        let packet = encode(model, print, &entry.1, NPC_POSE_BYTES);
        entry.2 = crate::net::rising_seq(entry.2);
        client.send_object_pose(id, entry.2, packet);
        s.sent += 1;
    }
}

/// Every tick while connected: our pose out, others' onto their puppets.
pub fn tick(m: &Mod, me: Guid, client: &Client, view: &View) {
    crate::anim::tidy(m);
    if OFF.load(Ordering::Acquire) {
        return;
    }
    {
        let mut s = SENDING.lock().unwrap_or_else(|e| e.into_inner());
        let here = larp_mod_api::game::coords(m, me);
        let watched = here.is_some_and(|h| view.states.iter().any(|(id, (st, at))| Some(*id) != view.id
            && at.elapsed().as_secs() < 3 && (st.pos[0] - h.x).hypot(st.pos[1] - h.y) < AUDIENCE_M));
        if watched && s.last.is_none_or(|at| at.elapsed().as_millis() >= EVERY_MS)
            && let Some(model) = crate::world::model_of(m, me)
            && let Some((print, locals, _, reach)) = sample(me)
        {
            let turn = LOOK_SENT.load(Ordering::Relaxed).then_some(s.seq as usize);
            let motion = s.rigs.entry(print).or_default();
            motion.observe(locals, &reach);
            // The clips we run go after the bones (crate::anim).
            let clips = crate::anim::own(me);
            // A rotating share of the minor bones each pose (NPC poses keep
            // one fixed set: theirs are too small to cycle in time).
            let mut packet = encode_turn(model, print, motion, larp_net::MAX_POSE - (16 * crate::anim::MOST + 3), turn);
            if !clips.is_empty() {
                packet.extend(crate::anim::encode(&clips));
            }
            s.bytes = Some(packet.len());
            s.last = Some(Instant::now());
            s.seq = crate::net::rising_seq(s.seq);
            client.send_pose(s.seq, packet);
        }
    }
    send_npcs(m, client, view);
    let old = TARGETS.read().ok().and_then(|t| t.clone()).unwrap_or_default();
    let mut new = HashMap::new();
    let players = view.poses.iter().map(|(id, p)| (*id, p, false));
    let npcs = view.object_poses.iter().map(|(id, p)| (*id, p, true));
    for (id, (seq, bytes, at), npc) in players.chain(npcs) {
        if at.elapsed().as_millis() > STALE_MS {
            continue;
        }
        let ped = if npc {
            puppets::clone_of(id)
        } else {
            view.players.contains_key(&id).then(|| puppets::ped_of(id)).flatten()
        };
        let Some(ped) = ped else { continue };
        let Some(skeleton) = pool::with_skeleton(ped, |s| s) else { continue };
        let now = Instant::now();
        let Some((model, shared, print, body)) = unwire(bytes) else { continue };
        // Clips after the bones (a sender since build 158): the puppet plays
        // them at the sender's time.
        let (body, clips) = match crate::anim::decode(body) {
            Some((bones, clips)) if unpack(bones, shared).is_some() => (bones, clips),
            _ => (body, Vec::new()),
        };
        if !npc {
            crate::anim::drive(m, id, ped, &clips, *at);
        }
        let rig = (model, shared, print);
        if !same_rig(m, ped, model, shared, print) { continue }
        let before = old.get(&skeleton).filter(|b| b.player == id && b.npc == npc && b.rig == rig && now.saturating_duration_since(b.at).as_millis() <= STALE_MS);
        let target = match before {
            Some(b) if b.seq == *seq => b.clone(),
            _ => {
                let Some(to) = unpack(body, shared) else { continue };
                let to = Arc::new(match before {
                    Some(b) => to.held_over(&b.to),
                    None => to,
                });
                let from = before.map_or_else(|| to.clone(), |b| b.displayed(now));
                let gap = before.map_or(0.05, |b| at.saturating_duration_since(b.at).as_secs_f32().clamp(0.02, 0.15));
                Target { player: id, npc, rig, seq: *seq, from, to, at: *at, started: now, gap }
            }
        };
        new.insert(skeleton, target);
    }
    if !new.is_empty() && !hook() {
        return;
    }
    if let Ok(mut t) = TARGETS.write() {
        *t = Some(new);
    }
}

/// Whether player `id`'s puppet shows their own poses now: their body is
/// theirs, frame by frame, and no task need act it out.
pub fn posed(id: u32) -> bool {
    TARGETS.read().ok().is_some_and(|t| t.as_ref().is_some_and(|t| t.values().any(|x| !x.npc && x.player == id && x.at.elapsed().as_millis() <= STALE_MS)))
}

/// `mod sixm poses`.
pub fn report(m: &Mod, view: Option<&View>) -> String {
    let me = larp_mod_api::game::player_ped(m);
    let own = SENDING.lock().ok().and_then(|s| s.bytes);
    // SAFETY: a live ped's skeleton, under the native lock.
    let shape = me.and_then(|p| pool::with_skeleton(p, |s| unsafe { shape(s) }.map(|(_, shared, n)| (shared, n))));
    // How far each posed puppet's bones are from ours (a mirror bot sends
    // our own pose back): mean and worst turn of shared bones, degrees.
    let ours = me.and_then(sample);
    let mut matches = Vec::new();
    for (&skeleton, t) in TARGETS.read().ok().and_then(|t| t.clone()).unwrap_or_default().iter() {
        if t.npc { continue }
        let Some(ped) = puppets::ped_of(t.player) else { continue };
        let theirs = sample(ped);
        if let (Some((pa, a, _, reach)), Some((pb, b, _, _))) = (&ours, &theirs)
            && pa == pb && a.len() == b.len()
        {
            let sent = (0..a.len()).filter(|&i| t.to.q.get(i).copied().flatten().is_some()).count();
            // Off by: each bone's turn from ours, times its reach (how far
            // that moves the body), so a wrong thigh counts, a lip not.
            let mut off: Vec<(f32, usize, f32)> = (0..a.len()).map(|i| {
                let d = (0..4).map(|k| a[i].0[k] * b[i].0[k]).sum::<f32>().abs().min(1.0);
                let angle = 2.0 * d.acos();
                (angle * reach[i].max(0.02), i, angle.to_degrees())
            }).collect();
            off.sort_by(|x, y| y.0.total_cmp(&x.0));
            let worst: Vec<String> = off.iter().take(5).map(|(cm, i, deg)| format!(
                "{i}{} {deg:.0}°/{:.0} cm", if t.to.q.get(*i).copied().flatten().is_some() { "" } else { "*" }, cm * 100.)).collect();
            let total: f32 = off.iter().map(|v| v.0).sum();
            matches.push(format!("#{} ({skeleton:x}): {sent}/{} bones sent, body off {:.0} cm in all; worst (* = not sent): {}",
                t.player, a.len(), total * 100., worst.join(", ")));
        }
    }
    // Each heard pose, and why it is not shown if it is not.
    if let Some(v) = view {
        for (&id, (seq, bytes, at)) in &v.poses {
            let ped = puppets::ped_of(id);
            let why = match unwire(bytes) {
                None => "not an SXR2 pose".to_owned(),
                Some((model, shared, print, body)) => {
                    let mine = ped.and_then(rig_of);
                    let their_model = ped.and_then(|p| crate::world::model_of(m, p));
                    if ped.is_none() { "no puppet".into() }
                    else if their_model != Some(model) { format!("model {model:x} but puppet is {their_model:x?}") }
                    else if mine != Some((shared, print)) { format!("rig {shared}/{print:08x} but puppet is {mine:?}") }
                    else if unpack(body, shared).is_none() && crate::anim::decode(body).is_none_or(|(bones, _)| unpack(bones, shared).is_none()) { "bones unreadable".into() }
                    else { "fits".into() }
                }
            };
            matches.push(format!("heard #{id} seq {seq}, {} ms old, {} bytes: {why}", at.elapsed().as_millis(), bytes.len()));
        }
    }
    format!(
        "{}NPC poses: {} sent (running, near, no model, no sample: {:?}), {} heard, {} clones posed\nhooked {}, last sent {:?} bytes (skeleton shared/all {:?}, model {:?}), {} poses heard, {} puppets posed, applied {} times",
        if matches.is_empty() { String::new() } else { format!("{}\n", matches.join("\n")) },
        NPC_SENDING.lock().map_or(0, |s| s.sent),
        NPC_SENDING.lock().map_or((0, 0, 0, 0, None), |s| (s.last_round.0, s.last_round.1, s.no_model, s.no_sample, s.last_refusal.clone())),
        view.map_or(0, |v| v.object_poses.len()),
        TARGETS.read().ok().and_then(|t| t.as_ref().map(|t| t.values().filter(|x| x.npc).count())).unwrap_or(0),
        HOOKED.load(Ordering::Relaxed),
        own, shape, me.and_then(|p| crate::world::model_of(m, p)).map(|v| format!("{v:x}")),
        view.map_or(0, |v| v.poses.len()),
        TARGETS.read().ok().and_then(|t| t.as_ref().map(HashMap::len)).unwrap_or(0),
        APPLIED.load(Ordering::Relaxed)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotations_survive_the_wire() {
        for q in [[0.0, 0.0, 0.0, 1.0], [0.5, -0.5, 0.5, -0.5], [0.8, 0.1, -0.55, 0.2]] {
            let l = q.iter().map(|v: &f32| v * v).sum::<f32>().sqrt();
            let q = q.map(|v| v / l);
            let back = unpack_quat(&pack_quat(q));
            let dot: f32 = (0..4).map(|k| q[k] * back[k]).sum();
            assert!(dot.abs() > 0.99999, "{q:?} {back:?}");
        }
    }

    const ID: [f32; 4] = [0., 0., 0., 1.];

    #[test]
    fn early_pose_arrival_blends_from_the_displayed_frame() {
        let now = Instant::now();
        let pose = |x| Arc::new(Pose { q: vec![Some(ID); 4], t: vec![(0, [x, 0., 0.])], age: Vec::new() });
        let mut target = Target { player: 4, npc: false, rig: (1, 4, 2), seq: 2, started: now, at: now, from: pose(0.), to: pose(1.), gap: 0.1 };
        let mid = now + std::time::Duration::from_millis(25);
        target.from = target.displayed(mid);
        target.to = pose(2.);
        target.started = mid;
        target.gap = 0.05;
        assert!((target.displayed(mid).t[0].1[0] - 0.25).abs() < 0.001);
        assert_eq!(target.displayed(mid + std::time::Duration::from_millis(50)).t[0].1[0], 2.);
        assert_eq!(blend_rotation([0., 0., 0., -1.], ID, 0.5), ID);
    }

    #[test]
    fn wire_round_trip_and_non_aligned_mask() {
        let mut m = Motion::default();
        m.observe(vec![(ID, [0.125, -0.25, 0., 0.]); 11], &[0.; 11]);
        m.shifted[8] = true;
        let mut w = encode(99, 123, &m, larp_net::MAX_POSE);
        let (model, shared, print, body) = unwire(&w).unwrap();
        assert_eq!((model, shared, print), (99, 11, 123));
        assert_eq!(&body[..2], &[255, 7]);
        let p = unpack(body, shared).unwrap();
        assert!(p.q[6].is_some() && p.q[10].unwrap()[3] > 0.99999);
        assert_eq!(p.t.len(), 3);
        assert!((p.t[2].1[1] + 0.25).abs() < 0.00001);
        assert_eq!(p.t[2].0, 8);
        assert!(unpack(&body[..body.len()-1], shared).is_none());
        w[HEADER+1] |= 128;
        assert!(unpack(&w[HEADER..], shared).is_none());
        w[..4].copy_from_slice(b"SXR1");
        assert!(unwire(&w).is_none());
    }

    #[test]
    fn cap_keeps_roots_then_the_furthest_reaching_bones() {
        // Bone i reaches 560 - i: the nearer the root, the more it moves.
        let reach: Vec<f32> = (0..560).map(|i| (560 - i) as f32).collect();
        let mut m = Motion::default();
        m.observe(vec![(ID, [0.; 4]); 560], &reach);
        m.shifted = vec![true; 560];
        let w = encode(1, 2, &m, larp_net::MAX_POSE);
        assert!(w.len() <= larp_net::MAX_POSE && w.len()+6 > larp_net::MAX_POSE);
        let p = unpack(&w[HEADER..], 560).unwrap();
        let kept = p.q.iter().flatten().count();
        // Nearest the root weigh most: a prefix of the chain is kept.
        for i in 0..560 { assert_eq!(p.q[i].is_some(), i < kept); }
        assert_eq!(p.t.iter().map(|v| v.0).collect::<Vec<_>>(), [0,1,2,3,4,5]);
    }

    #[test]
    fn far_reaching_bones_go_before_moving_near_ones() {
        let n = 400;
        // Bones 4..20 reach far but hold still; the rest twitch but reach
        // a centimetre (a face).
        let reach: Vec<f32> = (0..n).map(|i| if (4..20).contains(&i) { 0.5 } else { 0.01 }).collect();
        let mut m = Motion::default();
        m.observe(vec![(ID, [0.; 4]); n], &reach);
        let twitch = [0.6f32, 0.8, 0., 0.];
        let frame: Vec<Local> = (0..n).map(|i| if i >= 20 { (twitch, [0.; 4]) } else { (ID, [0.; 4]) }).collect();
        m.observe(frame, &reach);
        let p = unpack(&encode(1, 2, &m, larp_net::MAX_POSE)[HEADER..], n).unwrap();
        assert!((4..20).all(|i| p.q[i].is_some()));
        assert!(p.q.iter().flatten().count() < n);
    }

    #[test]
    fn blend_changes_masks_immediately() {
        let now = Instant::now();
        let half_turn = [0., 0., 1., 0.];
        let from = Arc::new(Pose { q: vec![Some(ID), Some(ID), None], t: vec![(0,[0.;3]), (1,[1.;3])], age: Vec::new() });
        let to = Arc::new(Pose { q: vec![Some(half_turn), None, Some(ID)], t: vec![(0,[1.;3]), (2,[2.;3])], age: Vec::new() });
        let target = Target { player: 1, npc: false, rig: (1,3,2), started: now, at: now, gap: 0.1, seq: 3, from, to };
        let start = target.displayed(now);
        assert_eq!(start.q, vec![Some(ID), None, Some(ID)]);
        assert_eq!(start.t, vec![(0,[0.;3]), (2,[2.;3])]);
        let mid = target.displayed(now + std::time::Duration::from_millis(50));
        assert!((mid.q[0].unwrap()[2] - 0.5_f32.sqrt()).abs() < 0.0001);
        assert!((mid.t[0].1[0] - 0.5).abs() < 0.0001);
    }

    #[test]
    fn rotating_turns_cover_every_bone_within_the_hold() {
        let n = 560;
        let reach: Vec<f32> = (0..n).map(|i| (n - i) as f32).collect();
        let recent = vec![0.; n];
        let cap = 150;
        let mut seen = vec![usize::MAX; n];
        for turn in 0..usize::from(HOLD_POSES) {
            let t = turns_to_send(&reach, &recent, 4, cap, turn);
            assert!(t.len() <= cap && t.windows(2).all(|w| w[0] < w[1]));
            assert!((0..4).all(|i| t.contains(&i)));
            for i in t { seen[i] = seen[i].min(turn); }
        }
        assert!(seen.iter().all(|&s| s != usize::MAX), "a bone was never sent within the hold");
        // The furthest reaching go every time.
        assert!((0..90).all(|i| (0..3).all(|turn| turns_to_send(&reach, &recent, 4, cap, turn).contains(&i))));
    }

    #[test]
    fn a_missing_bone_is_held_from_the_last_pose_then_let_go() {
        let id = Some([0., 0., 0., 1.]);
        let mut held = Pose { q: vec![id, id, Some([0., 0., 1., 0.])], t: vec![], age: Vec::new() };
        for k in 0..usize::from(HOLD_POSES) + 2 {
            held = Pose { q: vec![id, id, None], t: vec![], age: Vec::new() }.held_over(&held);
            assert_eq!(held.q[2].is_some(), k < usize::from(HOLD_POSES), "pose {k}");
        }
        // A rig change takes nothing over.
        let other = Pose { q: vec![id; 2], t: vec![], age: Vec::new() };
        assert!(Pose { q: vec![id, None, None], t: vec![], age: Vec::new() }.held_over(&other).q[1].is_none());
    }
}
