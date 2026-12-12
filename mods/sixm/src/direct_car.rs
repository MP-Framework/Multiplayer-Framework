//! Car copies made by the title's own vehicle-creation queue, which hands the
//! new car back, instead of CREATE_VEHICLE followed by a search of the pool by
//! place and model (the search is what made two requests near one spot
//! ambiguous, and what timed out).
//!
//! `title+0x4ABE250` takes a 0xC0-byte request (the same layout
//! CREATE_VEHICLE's packed arguments use: model +0x00, position +0x20,
//! heading +0x30, ...), three 32-byte callback descriptors and an out status
//! (5: queued), and returns the request id. A descriptor `{0, f, 0, 0}` has
//! the title wrap the plain function `f` itself: success `f(id, vehicle)`
//! (dispatch title+0x2E7E900), failure `f(id)` and a "still wanted" query
//! returning a byte (title+0x6127E0). Facts from the copied IDA database and
//! GotTwoApples' public notes for this build; the code here is our own.
//!
//! The title keeps the callbacks in its queue, so they must outlive this DLL:
//! a reload while a car is on its way would otherwise jump into freed code.
//! They are therefore a few bytes of machine code in memory that is never
//! freed, writing into a ring in that same memory. Nothing in them refers to
//! the DLL. The game tick reads the ring; an answer to a request a reloaded
//! copy of the mod made lands in that copy's ring and is never read (its car
//! is a leftover, as on any reload).

use larp_mod_api::Guid;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect,
};

const SUBMIT: usize = 0x4ABE250;
const SUBMIT_BYTES: [u8; 16] = [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0x68, 0x08, 0x00, 0x00, 0xC5, 0x78, 0x29, 0xBC];
const SUCCESS_DISPATCH: usize = 0x2E7E900;
const SUCCESS_DISPATCH_BYTES: [u8; 11] = [0x48, 0x8B, 0x01, 0x89, 0xD1, 0x4C, 0x89, 0xC2, 0x48, 0xFF, 0xE0];
const OTHER_DISPATCH: usize = 0x6127E0;
const OTHER_DISPATCH_BYTES: [u8; 8] = [0x48, 0x89, 0xC8, 0x89, 0xD1, 0x48, 0xFF, 0x20];
/// The queue answered "queued" (the request id is real).
const QUEUED: u32 = 5;

/// Entries in the ring: far more than requests in flight.
const RING: usize = 64;
/// An answer nobody claims within this is a car nobody wants.
const UNCLAIMED_FOR: Duration = Duration::from_secs(20);

/// `0xC0` bytes, 16-aligned: what the queue reads.
#[repr(C, align(16))]
struct Request([u8; 0xC0]);

impl Request {
    fn new(model: u64, at: [f32; 3], heading: f32) -> Self {
        let mut r = Request([0; 0xC0]);
        let mut put = |at: usize, b: &[u8]| r.0[at..at + b.len()].copy_from_slice(b);
        put(0x00, &model.to_le_bytes());
        put(0x1C, &u32::MAX.to_le_bytes());
        for (i, v) in [at[0], at[1], at[2].max(-99.0), 0.0].iter().enumerate() {
            put(0x20 + i * 4, &v.to_le_bytes());
        }
        put(0x30, &heading.to_le_bytes());
        put(0x38, &[1, 1, 0, 0]);
        put(0x3C, &(-1i32).to_le_bytes());
        put(0x48, &[1]);
        put(0x54, &3.0f32.to_le_bytes());
        put(0x60, &9u32.to_le_bytes());
        // +0x68: the pointer to the (empty) inline list at +0x70, set by the caller.
        put(0xA8, &heading.to_le_bytes());
        put(0xB4, &(-1i32).to_le_bytes());
        r
    }
}

/// The stubs and their ring, made once and never freed.
struct Stubs { success: usize, failure: usize, wanted: usize, ring: usize }

/// One ring entry: request id, a written flag, the car (0: failed).
const ENTRY: usize = 16;

fn stubs() -> Option<&'static Stubs> {
    static STUBS: OnceLock<Option<Stubs>> = OnceLock::new();
    STUBS.get_or_init(|| {
        // SAFETY: a fresh private allocation: one page of code, one of data.
        let mem = unsafe { VirtualAlloc(std::ptr::null(), 0x2000, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize;
        if mem == 0 { return None; }
        let (code, data) = (mem, mem + 0x1000);
        let counter = data;
        let ring = data + 16;
        let mut c: Vec<u8> = Vec::new();
        let rel = |c: &Vec<u8>, len_after: usize, target: usize| -> [u8; 4] {
            let next = code + c.len() + len_after;
            ((target as isize - next as isize) as i32).to_le_bytes()
        };
        // failure(ecx = id): the car is 0, then as success.
        c.extend([0x31, 0xD2]); // xor edx, edx
        let success = code + c.len();
        // success(ecx = id, rdx = car)
        c.extend([0xB8, 1, 0, 0, 0]); // mov eax, 1
        c.extend([0xF0, 0x0F, 0xC1, 0x05]); // lock xadd [rip+d], eax
        let d = rel(&c, 4, counter); c.extend(d);
        c.extend([0x83, 0xE0, (RING - 1) as u8]); // and eax, RING-1
        c.extend([0xC1, 0xE0, 0x04]); // shl eax, 4
        c.extend([0x4C, 0x8D, 0x05]); // lea r8, [rip+d]
        let d = rel(&c, 4, ring); c.extend(d);
        c.extend([0x49, 0x89, 0x54, 0x00, 0x08]); // mov [r8+rax+8], rdx
        c.extend([0x41, 0x89, 0x0C, 0x00]); // mov [r8+rax], ecx
        c.extend([0x41, 0xC7, 0x44, 0x00, 0x04, 1, 0, 0, 0]); // mov dword [r8+rax+4], 1
        c.extend([0xC3]); // ret
        while c.len() % 16 != 0 { c.push(0xCC); }
        let wanted = code + c.len();
        c.extend([0xB0, 0x01, 0xC3]); // mov al, 1; ret
        // SAFETY: `code` is this allocation's first page, writable now.
        unsafe { std::ptr::copy_nonoverlapping(c.as_ptr(), code as *mut u8, c.len()); }
        let mut old = 0u32;
        // SAFETY: the code page of our own allocation.
        if unsafe { VirtualProtect(code as *const _, 0x1000, PAGE_EXECUTE_READ, &mut old) } == 0 { return None; }
        let failure = code;
        Some(Stubs { success, failure, wanted, ring })
    }).as_ref()
}

/// Whether the title's code at the queue and its dispatches is the code this
/// was written against, and the stubs are there.
pub(crate) fn available() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        crate::pool::matches_code(SUBMIT, &SUBMIT_BYTES)
            && crate::pool::matches_code(SUCCESS_DISPATCH, &SUCCESS_DISPATCH_BYTES)
            && crate::pool::matches_code(OTHER_DISPATCH, &OTHER_DISPATCH_BYTES)
            && stubs().is_some()
    }) && !OFF.load(std::sync::atomic::Ordering::Relaxed)
}

/// Counts since load: asked, queued, cars handed back, no car, handed back
/// but not resolvable, unclaimed and retired.
static COUNTS: [std::sync::atomic::AtomicU32; 6] = [const { std::sync::atomic::AtomicU32::new(0) }; 6];
/// Answers other than queued, by status (0..=5, 6 for anything else).
static STATUS: [std::sync::atomic::AtomicU32; 7] = [const { std::sync::atomic::AtomicU32::new(0) }; 7];
fn count(i: usize) { COUNTS[i].fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
pub(crate) fn counts() -> String {
    let c: Vec<u32> = COUNTS.iter().map(|c| c.load(std::sync::atomic::Ordering::Relaxed)).collect();
    let st: Vec<String> = STATUS.iter().enumerate().filter_map(|(i, n)| {
        let n = n.load(std::sync::atomic::Ordering::Relaxed);
        (n > 0).then(|| format!("{}x{n}", if i == 6 { "other".into() } else { i.to_string() }))
    }).collect();
    format!("asked {}, queued {}, cars back {}, refused by the title {}, unresolved {}, unclaimed and retired {}; not queued by status: [{}]", c[0], c[1], c[2], c[3], c[4], c[5], st.join(" "))
}

/// Off by default: a car the queue makes is a mission entity of no script,
/// which larp's script cannot delete (DELETE_VEHICLE is refused and
/// SET_ENTITY_AS_MISSION_ENTITY does not take it over). Retired copies
/// stayed, reached the title's 100 script cars and every later car request,
/// either path, was refused (status 2; 2026-12-12, build 164). `mod sixm
/// directcars on` for tests until the request names our script as owner.
pub(crate) static OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// What came back for each request, and when, on the game thread.
#[derive(Default)]
struct Answers { got: HashMap<u32, (usize, Instant)>, asked: HashMap<u32, Instant> }
static ANSWERS: Mutex<Option<Answers>> = Mutex::new(None);
fn answers<T>(f: impl FnOnce(&mut Answers) -> T) -> T {
    f(ANSWERS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Answers::default))
}

/// Asks the title's queue for a car. `Some(id)` when it queued it.
pub(crate) fn submit(model: u64, at: [f32; 3], heading_degrees: f32) -> Option<u32> {
    if !available() || model == 0 || !at.iter().all(|v| v.is_finite())
        || at[0].abs() >= 32_000.0 || at[1].abs() >= 32_000.0 || at[2].abs() >= 2_600.0 { return None; }
    let s = stubs()?;
    let base = crate::pool::title()?;
    let mut r = Request::new(model, at, heading_degrees.to_radians());
    let list = r.0.as_ptr() as usize + 0x70;
    r.0[0x68..0x70].copy_from_slice(&(list as u64).to_le_bytes());
    let callbacks: [u64; 12] = [0, s.success as u64, 0, 0, 0, s.failure as u64, 0, 0, 0, s.wanted as u64, 0, 0];
    let mut status = 0u32;
    // SAFETY: the entry's code was checked (available); the request and
    // descriptors are read during the call and copied into the queue.
    let id = unsafe {
        let f: extern "system" fn(*mut Request, *const u64, *mut u32) -> u32 = std::mem::transmute(base + SUBMIT);
        f(&mut r, callbacks.as_ptr(), &mut status)
    };
    let queued = status == QUEUED && id != u32::MAX;
    count(0); if queued { count(1); } else { STATUS[(status as usize).min(6)].fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
    crate::stats::event(format!("ev=direct_car phase=submit model={model:016x} status={status} queued={}", u8::from(queued)));
    queued.then(|| { answers(|a| a.asked.insert(id, Instant::now())); id })
}

/// Moves the ring's answers into [`ANSWERS`]. Game thread, every tick.
fn drain() {
    let Some(s) = stubs() else { return };
    for i in 0..RING {
        let e = s.ring + i * ENTRY;
        // SAFETY: our own ring; the flag is written last by the stub (x86
        // stores are not reordered with other stores).
        unsafe {
            let flag = &*((e + 4) as *const std::sync::atomic::AtomicU32);
            if flag.load(std::sync::atomic::Ordering::Acquire) != 1 { continue; }
            let id = (e as *const u32).read_volatile();
            let car = ((e + 8) as *const usize).read_volatile();
            flag.store(0, std::sync::atomic::Ordering::Release);
            answers(|a| { a.got.insert(id, (car, Instant::now())); });
        }
    }
}

/// What request `id` got: `None` still on its way, `Some(None)` no car,
/// `Some(Some(guid))` the car, live in the pool. Taken once.
pub(crate) fn take(id: u32) -> Option<Option<Guid>> {
    drain();
    let (car, _) = answers(|a| { let got = a.got.remove(&id); if got.is_some() { a.asked.remove(&id); } got })?;
    if car == 0 {
        count(3);
        crate::stats::event("ev=direct_car phase=failed".to_string());
        return Some(None);
    }
    // SAFETY: the game thread, outside the native lock; the car was just
    // made for us (a mission car of owner 6) and nothing else removes it.
    let guid = unsafe { crate::pool::guid_for_created(crate::pool::CreatedKind::Vehicle, car) };
    if guid.is_some() { count(2); }
    if guid.is_none() { count(4); crate::stats::event("ev=direct_car phase=unresolved".to_string()); }
    Some(guid)
}

/// Request `id` is no longer wanted (its copy went or gave up waiting).
pub(crate) fn abandon(id: u32) {
    answers(|a| { a.asked.remove(&id); });
}

/// Every tick: cars that came for requests nobody wants any more are retired.
pub(crate) fn tick(m: &larp_mod_api::Mod) {
    if stubs().is_none() { return; }
    drain();
    let stale: Vec<(u32, usize)> = answers(|a| {
        let now = Instant::now();
        let gone: Vec<u32> = a.got.iter()
            .filter(|(id, (_, at))| !a.asked.contains_key(id) || now.saturating_duration_since(*at) > UNCLAIMED_FOR)
            .map(|(id, _)| *id).collect();
        a.asked.retain(|_, at| now.saturating_duration_since(*at) < Duration::from_secs(120));
        gone.into_iter().filter_map(|id| a.got.remove(&id).map(|(car, _)| (id, car))).collect()
    });
    for (_, car) in stale {
        if car == 0 { continue; }
        // SAFETY: as in [`take`].
        if let Some(g) = unsafe { crate::pool::guid_for_created(crate::pool::CreatedKind::Vehicle, car) } {
            count(5);
            crate::stats::event("ev=direct_car phase=unclaimed_retired".to_string());
            crate::puppets::retire_car(m, g);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_request_has_the_queues_layout() {
        let r = Request::new(0x1122334455667788, [1.0, 2.0, -500.0], 0.5);
        assert_eq!(u64::from_le_bytes(r.0[0..8].try_into().unwrap()), 0x1122334455667788);
        assert_eq!(f32::from_le_bytes(r.0[0x28..0x2C].try_into().unwrap()), -99.0);
        assert_eq!(f32::from_le_bytes(r.0[0x30..0x34].try_into().unwrap()), 0.5);
        assert_eq!(&r.0[0x38..0x3C], &[1, 1, 0, 0]);
        assert_eq!(i32::from_le_bytes(r.0[0x3C..0x40].try_into().unwrap()), -1);
        assert_eq!(r.0[0x48], 1);
        assert_eq!(u32::from_le_bytes(r.0[0x60..0x64].try_into().unwrap()), 9);
        assert_eq!(f32::from_le_bytes(r.0[0xA8..0xAC].try_into().unwrap()), 0.5);
        assert_eq!(std::mem::align_of::<Request>(), 16);
    }
    #[test]
    fn the_stubs_record_answers_in_their_ring() {
        let s = stubs().expect("stubs");
        // SAFETY: calling our own stubs as the title would.
        unsafe {
            let ok: extern "system" fn(u32, usize) = std::mem::transmute(s.success);
            let no: extern "system" fn(u32) = std::mem::transmute(s.failure);
            let wanted: extern "system" fn(u32) -> u8 = std::mem::transmute(s.wanted);
            ok(41, 0xABCD_0000);
            no(42);
            assert_eq!(wanted(43), 1);
        }
        drain();
        answers(|a| {
            assert_eq!(a.got.get(&41).map(|g| g.0), Some(0xABCD_0000));
            assert_eq!(a.got.get(&42).map(|g| g.0), Some(0));
            a.got.clear();
        });
    }
}
