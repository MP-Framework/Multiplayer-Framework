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

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Instant;

use larp_mod_api::{Guid, Mod};
use larp_net::{Client, View};

use crate::{pool, puppets};

/// The bones sent: those that turned by more than a few degrees against
/// their parent between standing, crouching and running (the face apart),
/// and the hips and spine.
const BONES: [u16; 151] = [0, 1, 2, 3, 4, 20, 24, 25, 27, 29, 30, 31, 34, 35, 38, 39, 40, 43, 52, 54, 56, 60, 61, 63, 70, 76, 80, 86, 90, 102, 103, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 123, 124, 125, 126, 131, 132, 134, 139, 141, 146, 147, 148, 154, 165, 169, 170, 171, 177, 178, 184, 186, 190, 194, 197, 199, 200, 202, 204, 205, 206, 207, 214, 215, 217, 218, 219, 323, 324, 325, 326, 339, 340, 341, 342, 343, 347, 348, 349, 350, 351, 356, 357, 358, 359, 363, 364, 365, 366, 371, 373, 379, 384, 386, 389, 390, 393, 394, 405, 406, 409, 410, 411, 415, 419, 422, 424, 425, 427, 429, 430, 431, 432, 439, 440, 442, 443, 444, 445, 446, 459, 460, 461, 462, 491, 492, 503, 539, 541, 548, 553, 567, 577, 578, 579, 580];
/// The shared bones of the skeleton these indices are of (the player's);
/// others are left to their own animation.
const SHARED: usize = 596;
/// The bones whose place against their parent is sent too (root and hips).
const PLACED: [u16; 5] = [0, 1, 38, 106, 107];
const BYTES: usize = BONES.len() * 6 + PLACED.len() * 6;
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
    q: [[f32; 4]; BONES.len()],
    t: [[f32; 3]; PLACED.len()],
}

fn unpack(b: &[u8]) -> Option<Pose> {
    if b.len() != BYTES {
        return None;
    }
    let mut p = Pose { q: [[0.0; 4]; BONES.len()], t: [[0.0; 3]; PLACED.len()] };
    for (i, q) in p.q.iter_mut().enumerate() {
        *q = unpack_quat(&b[6 * i..]);
    }
    for (i, t) in p.t.iter_mut().enumerate() {
        for (k, v) in t.iter_mut().enumerate() {
            let at = BONES.len() * 6 + 6 * i + 2 * k;
            *v = f32::from(i16::from_le_bytes([b[at], b[at + 1]])) / 1000.0;
        }
    }
    Some(p)
}

/// What a puppet's skeleton is to show: the pose before and the newest, to
/// move between.
#[derive(Clone)]
struct Target {
    player: u32,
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
        if t <= 0.0 { return self.from.clone(); }
        Arc::new(Pose {
            q: std::array::from_fn(|i| blend_rotation(self.from.q[i], self.to.q[i], t)),
            t: std::array::from_fn(|i| std::array::from_fn(|k| self.from.t[i][k] + (self.to.t[i][k] - self.from.t[i][k]) * t)),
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

/// Puts `target`'s pose on the skeleton the title just built.
///
/// # Safety
/// `skeleton` is the one the title is building on this thread.
unsafe fn put(skeleton: usize, target: &Target) {
    // SAFETY: by the caller's contract; model space starts 48 * (n + 1) in.
    unsafe {
        let Some((buffer, shared, n)) = shape(skeleton) else { return };
        if shared != SHARED {
            return;
        }
        let bones = std::slice::from_raw_parts_mut((buffer + 48 * (n + 1)) as *mut Bone, n);
        let t = target.progress(Instant::now());
        OWN.with_borrow_mut(|own| {
            own.clear();
            own.extend_from_slice(bones);
            let mut next = 0;
            let mut placed = 0;
            for i in 0..n {
                let p = parent(skeleton, shared, i);
                let (mut q, mut at) = match p {
                    Some(p) => local(&own[p], &own[i]),
                    None => (own[i].q, own[i].t),
                };
                if next < BONES.len() && usize::from(BONES[next]) == i {
                    let (a, b) = (target.from.q[next], target.to.q[next]);
                    q = blend_rotation(a, b, t);
                    next += 1;
                }
                if placed < PLACED.len() && usize::from(PLACED[placed]) == i {
                    for k in 0..3 {
                        at[k] = target.from.t[placed][k] * (1.0 - t) + target.to.t[placed][k] * t;
                    }
                    placed += 1;
                }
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
fn sample(me: Guid) -> Option<Vec<u8>> {
    pool::with_skeleton(me, |skeleton| {
        // SAFETY: a live ped's skeleton, under the native lock.
        unsafe {
            let (buffer, shared, n) = shape(skeleton)?;
            if shared != SHARED {
                return None;
            }
            let bones = std::slice::from_raw_parts((buffer + 48 * (n + 1)) as *const Bone, n);
            let against = |i: usize| match parent(skeleton, shared, i) {
                Some(p) => local(&bones[p], &bones[i]),
                None => (bones[i].q, bones[i].t),
            };
            let mut out = Vec::with_capacity(BYTES);
            for &i in &BONES {
                out.extend_from_slice(&pack_quat(against(usize::from(i)).0));
            }
            for &i in &PLACED {
                let at = against(usize::from(i)).1;
                for v in &at[..3] {
                    out.extend_from_slice(&((v * 1000.0).clamp(-32000.0, 32000.0) as i16).to_le_bytes());
                }
            }
            Some(out)
        }
    })?
}

struct Sending {
    last: Option<Instant>,
    seq: u32,
}

static SENDING: std::sync::Mutex<Sending> = std::sync::Mutex::new(Sending { last: None, seq: 0 });

/// Every tick while connected: our pose out, others' onto their puppets.
pub fn tick(me: Guid, client: &Client, view: &View) {
    if OFF.load(Ordering::Acquire) {
        return;
    }
    {
        let mut s = SENDING.lock().unwrap_or_else(|e| e.into_inner());
        if !view.players.is_empty() && s.last.is_none_or(|at| at.elapsed().as_millis() >= EVERY_MS)
            && let Some(pose) = sample(me)
        {
            s.last = Some(Instant::now());
            s.seq = s.seq.wrapping_add(1);
            client.send_pose(s.seq, pose);
        }
    }
    let old = TARGETS.read().ok().and_then(|t| t.clone()).unwrap_or_default();
    let mut new = HashMap::new();
    for (&id, (seq, bytes, at)) in &view.poses {
        if at.elapsed().as_millis() > STALE_MS || !view.players.contains_key(&id) {
            continue;
        }
        let Some(skeleton) = puppets::ped_of(id).and_then(|ped| pool::with_skeleton(ped, |s| s)) else { continue };
        let now = Instant::now();
        let before = old.get(&skeleton).filter(|b| b.player == id && now.saturating_duration_since(b.at).as_millis() <= STALE_MS);
        let target = match before {
            Some(b) if b.seq == *seq => b.clone(),
            _ => {
                let Some(to) = unpack(bytes).map(Arc::new) else { continue };
                let from = before.map_or_else(|| to.clone(), |b| b.displayed(now));
                let gap = before.map_or(0.05, |b| at.duration_since(b.at).as_secs_f32().clamp(0.02, 0.15));
                Target { player: id, seq: *seq, from, to, at: *at, started: now, gap }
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

/// `mod sixm poses`.
pub fn report(m: &Mod, view: Option<&View>) -> String {
    let own = larp_mod_api::game::player_ped(m).and_then(sample).map(|p| p.len());
    format!(
        "hooked {}, our pose {:?} bytes, {} poses heard, {} puppets posed, applied {} times",
        HOOKED.load(Ordering::Relaxed),
        own,
        view.map_or(0, |v| v.poses.len()),
        TARGETS.read().ok().and_then(|t| t.as_ref().map(HashMap::len)).unwrap_or(0),
        APPLIED.load(Ordering::Relaxed)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn early_pose_arrival_blends_from_the_displayed_frame() {
        let now = Instant::now();
        let pose = |x| Arc::new(Pose { q: [[0.,0.,0.,1.]; BONES.len()], t: [[x,0.,0.]; PLACED.len()] });
        let prev = Target { player: 4, seq: 2, started: now, at: now, from: pose(0.), to: pose(1.), gap: 0.1 };
        let mid = now + std::time::Duration::from_millis(25);
        let next = Target { player: 4, seq: 3, started: mid, at: mid, from: prev.displayed(mid), to: pose(2.), gap: 0.05 };
        assert!((next.displayed(mid).t[0][0] - 0.25).abs() < 0.001);
        assert_eq!(next.displayed(mid + std::time::Duration::from_millis(50)).t[0][0], 2.);
        assert_eq!(blend_rotation([0.,0.,0.,-1.], [0.,0.,0.,1.], 0.5), [0.,0.,0.,1.]);
    }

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

    #[test]
    fn a_pose_fits_a_datagram() {
        assert!(BYTES <= larp_net::MAX_POSE);
        assert!(BONES.is_sorted() && PLACED.iter().all(|p| BONES.contains(p)));
    }
}
