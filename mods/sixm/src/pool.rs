//! Everyone the game has made, read from its own ped pool.
//!
//! The searches by place (`GET_CLOSEST_PED`, `GET_CLOSEST_VEHICLE`) leave
//! most of the traffic out: the vehicle one passes only a few population
//! types and refuses cars by who sits in them (title+0x4AAD3A0).
//!
//! The addresses are one build's. They are used only where the title's code
//! at them is the code they were read from.

use std::sync::OnceLock;

use larp_mod_api::Guid;

const LOCK: (usize, [u8; 8]) = (0x4B40, [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53]);
const UNLOCK: (usize, [u8; 8]) = (0x4D9_DAB0, [0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10, 0x75, 0x2A]);
/// `(object, out guid, 2)`: the script guid of an entity.
const GUID_OF: (usize, [u8; 8]) = (0x1FB_BAC0, [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0xC5]);
const NATIVE_LOCK: usize = 0xAAD_44E0;
/// Entity pools by the pool bits of a handle; 3 holds the peds.
const POOLS: usize = 0xABB_E7C0;
const PEDS: usize = 3;
const VEHICLES: usize = 2;
const MOST: usize = 4096;

#[repr(C)]
struct Region {
    base: usize,
    allocation: usize,
    allocation_protect: u32,
    partition: u16,
    size: usize,
    state: u32,
    protect: u32,
    kind: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualQuery(at: *const u8, info: *mut [usize; 6], size: usize) -> usize;
    fn ReadProcessMemory(process: isize, at: *const u8, to: *mut u8, size: usize, got: *mut usize) -> i32;
    fn GetModuleHandleA(name: *const u8) -> usize;
}

/// Copies `to.len()` bytes from `at`, if all can be read. Asking about one
/// address with `VirtualQuery` walks every page of the region it is in:
/// milliseconds in the title's heaps, and a game stood still in one for 30 s
/// until its own watchdog ended it (2026-12-12).
fn copy(at: usize, to: &mut [u8]) -> bool {
    let mut got = 0;
    // SAFETY: into our own buffer; from ourselves (-1), where a bad address
    // fails the call.
    at > 0x1_0000 && unsafe { ReadProcessMemory(-1, at as *const u8, to.as_mut_ptr(), to.len(), &mut got) } != 0 && got == to.len()
}

fn query(at: usize) -> Option<Region> {
    // SAFETY: an all-zero Region is a value; the call only fills it.
    let mut r: Region = unsafe { std::mem::zeroed() };
    // SAFETY: VirtualQuery reads no memory at `at`.
    let n = unsafe { VirtualQuery(at as *const u8, (&raw mut r).cast(), size_of::<Region>()) };
    (n != 0).then_some(r)
}

fn holds(at: usize, code: &[u8; 8]) -> bool {
    let mut there = [0; 8];
    copy(at, &mut there) && there == *code
}

static BASE: OnceLock<Option<usize>> = OnceLock::new();

/// Where the title is mapped, if it is the build these addresses are for. The
/// first answer is kept, that it is not there too.
pub(crate) fn title() -> Option<usize> {
    *BASE.get_or_init(find_title)
}

/// [`title`] for where it may not be mapped yet, as when this mod loads: only
/// a title that was found is kept.
pub(crate) fn title_if_there() -> Option<usize> {
    if let Some(Some(base)) = BASE.get() { return Some(*base); }
    let found = find_title();
    if found.is_some() { let _ = BASE.set(found); }
    found
}

/// Walks all of memory where the title has another name: not for ticks.
fn find_title() -> Option<usize> {
    let is = |base: usize| [LOCK, UNLOCK, GUID_OF].iter().all(|(rva, code)| holds(base + rva, code));
    // SAFETY: looks a loaded module up by name.
    let named = unsafe { GetModuleHandleA(c"larp-image-b99f876b74d4a77f.dll".as_ptr().cast()) };
    if named != 0 && is(named) {
        return Some(named);
    }
    // Under another name, or mapped by hand.
    let mut at = 0x1_0000;
    let mut last = 0;
    while let Some(r) = query(at) {
        if r.state != 0x1_0000 && r.allocation != last {
            last = r.allocation;
            if is(last) {
                return Some(last);
            }
        }
        at = r.base.checked_add(r.size)?;
    }
    None
}

/// A ped's skeleton (its vtable+A8h).
const SKELETON: (usize, [u8; 8]) = (0x4E2_58A0, [0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE]);

/// Runs `f` on the skeleton of `ped`, under the lock natives take.
pub fn with_skeleton<T>(ped: Guid, f: impl FnOnce(usize) -> T) -> Option<T> {
    let base = title()?;
    if !holds(base + SKELETON.0, &SKELETON.1) {
        return None;
    }
    // SAFETY: the code at the functions is this build's; the pool is walked
    // under the lock natives take, and bounded.
    unsafe {
        let lock: extern "system" fn(usize) = std::mem::transmute(base + LOCK.0);
        let unlock: extern "system" fn(usize) = std::mem::transmute(base + UNLOCK.0);
        let guid_of: extern "system" fn(usize, *mut u64, u32) = std::mem::transmute(base + GUID_OF.0);
        let skeleton: extern "system" fn(usize) -> usize = std::mem::transmute(base + SKELETON.0);
        lock(base + NATIVE_LOCK);
        let mut found = None;
        let pool = *((base + POOLS + PEDS * 8) as *const usize);
        if pool != 0 {
            let items = *(pool as *const usize);
            let size = *((pool + 8) as *const u32) as usize;
            let capacity = (*((pool + 12) as *const u32) as usize).min(MOST);
            let flags = *((pool + 40) as *const *const u32);
            let mask = *((pool + 48) as *const u32);
            for i in 0..capacity {
                if *flags.add(i) & mask != mask {
                    continue;
                }
                let mut guid = [0u64; 2];
                guid_of(items + i * size, guid.as_mut_ptr(), 2);
                if guid[0] == ped.low && guid[1] == ped.high {
                    let s = skeleton(items + i * size);
                    if s != 0 {
                        found = Some(s);
                    }
                    break;
                }
            }
        }
        let out = found.map(f);
        unlock(base + NATIVE_LOCK);
        out
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub(crate) fn VirtualAlloc(at: *const std::ffi::c_void, len: usize, kind: u32, protect: u32) -> *mut u8;
    fn VirtualProtect(at: *const u8, len: usize, protect: u32, old: *mut u32) -> i32;
    fn FlushInstructionCache(process: isize, at: *const u8, len: usize) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> isize;
    fn Thread32First(snap: isize, e: *mut [u32; 7]) -> i32;
    fn Thread32Next(snap: isize, e: *mut [u32; 7]) -> i32;
    fn OpenThread(access: u32, inherit: i32, id: u32) -> isize;
    fn SuspendThread(t: isize) -> u32;
    fn ResumeThread(t: isize) -> u32;
    fn CloseHandle(h: isize) -> i32;
    fn GetCurrentThreadId() -> u32;
    fn GetCurrentProcessId() -> u32;
}

/// Writes the title's code at `at` with every other thread stopped.
pub(crate) fn patch(at: usize, code: &[u8]) {
    let mut held = Vec::with_capacity(512);
    // SAFETY: every thread suspended here is resumed below; nothing between
    // allocates or locks. `at` is code of the title's the caller compared.
    unsafe {
        let snap = CreateToolhelp32Snapshot(4, 0);
        let mut e = [0u32; 7];
        e[0] = size_of_val(&e) as u32;
        let mut more = Thread32First(snap, &mut e);
        while more != 0 && held.len() < 512 {
            // THREADENTRY32: the thread's id at +8, its process's at +12.
            if e[3] == GetCurrentProcessId() && e[2] != GetCurrentThreadId() {
                let t = OpenThread(2, 0, e[2]);
                if t != 0 {
                    SuspendThread(t);
                    held.push(t);
                }
            }
            more = Thread32Next(snap, &mut e);
        }
        CloseHandle(snap);
        let mut old = 0;
        if VirtualProtect(at as *const u8, code.len(), 0x40, &mut old) != 0 {
            std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len());
            VirtualProtect(at as *const u8, code.len(), old, &mut old);
            FlushInstructionCache(-1, at as *const u8, code.len());
        }
        for t in held {
            ResumeThread(t);
            CloseHandle(t);
        }
    }
}

/// Every ped there is; `None` on a build this does not know.
pub fn peds() -> Option<Vec<Guid>> {
    all(PEDS,false)
}

/// Every vehicle there is, likewise.
pub fn vehicles() -> Option<Vec<Guid>> {
    all(VEHICLES,false)
}

/// Unlike the best-effort traffic list, a binding snapshot must never silently
/// turn an unavailable/truncated pool or unreadable handle into a missing car.
pub fn ped_snapshot() -> Option<Vec<Guid>> { all(PEDS,true) }

pub fn vehicle_snapshot() -> Option<Vec<Guid>> { all(VEHICLES,true) }

fn all(which: usize, strict: bool) -> Option<Vec<Guid>> {
    let base = title()?;
    let mut found = Vec::new();
    let mut complete=false;
    // SAFETY: the code at the three functions is this build's; the pool's
    // layout is read under the lock natives take, and bounded.
    unsafe {
        let lock: extern "system" fn(usize) = std::mem::transmute(base + LOCK.0);
        let unlock: extern "system" fn(usize) = std::mem::transmute(base + UNLOCK.0);
        let guid_of: extern "system" fn(usize, *mut u64, u32) = std::mem::transmute(base + GUID_OF.0);
        lock(base + NATIVE_LOCK);
        let pool = *((base + POOLS + which * 8) as *const usize);
        if pool != 0 {
            let items = *(pool as *const usize);
            let size = *((pool + 8) as *const u32) as usize;
            let raw_capacity = *((pool + 12) as *const u32) as usize;
            let capacity = raw_capacity.min(MOST);
            let flags = *((pool + 40) as *const *const u32);
            let mask = *((pool + 48) as *const u32);
            complete=raw_capacity<=MOST && size>0 && items!=0 && !flags.is_null() && mask!=0;
            let scan = if strict && !complete { 0 } else { capacity };
            for i in 0..scan {
                if *flags.add(i) & mask != mask {
                    continue;
                }
                let mut guid = [0u64; 2];
                guid_of(items + i * size, guid.as_mut_ptr(), 2);
                let g = Guid { low: guid[0], high: guid[1] };
                if g.is_some() {
                    found.push(g);
                } else { complete=false; }
            }
        }
        unlock(base + NATIVE_LOCK);
    }
    (!strict || complete).then_some(found)
}

/// Runs `f` on `ped`'s pool item (its entity), under the lock natives take.
pub fn with_item<T>(ped: Guid, f: impl FnOnce(usize) -> T) -> Option<T> {
    let base = title()?;
    // SAFETY: as `with_skeleton`: this build's functions, the pool walked
    // under the lock natives take, and bounded.
    unsafe {
        let lock: extern "system" fn(usize) = std::mem::transmute(base + LOCK.0);
        let unlock: extern "system" fn(usize) = std::mem::transmute(base + UNLOCK.0);
        let guid_of: extern "system" fn(usize, *mut u64, u32) = std::mem::transmute(base + GUID_OF.0);
        lock(base + NATIVE_LOCK);
        let mut found = None;
        let pool = *((base + POOLS + PEDS * 8) as *const usize);
        if pool != 0 {
            let items = *(pool as *const usize);
            let size = *((pool + 8) as *const u32) as usize;
            let capacity = (*((pool + 12) as *const u32) as usize).min(MOST);
            let flags = *((pool + 40) as *const *const u32);
            let mask = *((pool + 48) as *const u32);
            for i in 0..capacity {
                if *flags.add(i) & mask != mask {
                    continue;
                }
                let mut guid = [0u64; 2];
                guid_of(items + i * size, guid.as_mut_ptr(), 2);
                if guid[0] == ped.low && guid[1] == ped.high {
                    found = Some(items + i * size);
                    break;
                }
            }
        }
        let out = found.map(f);
        unlock(base + NATIVE_LOCK);
        out
    }
}


/// Runs `f(title base)` with the title's native lock held (the lock natives
/// run under). `None` when the title or its lock functions do not check out.
pub(crate) fn with_native_lock<T>(f: impl FnOnce(usize) -> T) -> Option<T> {
    let base = title()?;
    // SAFETY: title() verified the lock entry points.
    unsafe {
        let lock: extern "system" fn(usize) = std::mem::transmute(base + LOCK.0);
        let unlock: extern "system" fn(usize) = std::mem::transmute(base + UNLOCK.0);
        lock(base + NATIVE_LOCK);
        let out = f(base);
        unlock(base + NATIVE_LOCK);
        Some(out)
    }
}

/// Recheck guarded entry bytes without calling the target.
pub(crate) fn matches_code(rva: usize, bytes: &[u8]) -> bool {
    let Some(at) = title().and_then(|base| base.checked_add(rva)) else { return false };
    !bytes.is_empty() && readable(at, bytes.len())
        // SAFETY: the byte range in the build-checked title is readable.
        && unsafe { std::slice::from_raw_parts(at as *const u8, bytes.len()) } == bytes
}

/// A fresh engine receipt names a pool item, not a script handle.
#[allow(dead_code)]
pub(crate) enum CreatedKind { Ped, Vehicle }

fn item_slot(items: usize, stride: usize, capacity: usize, item: usize) -> Option<usize> {
    if items == 0 || stride == 0 || capacity == 0 || capacity > MOST {
        return None;
    }
    // A malformed pool must not wrap the range back into low memory.
    items.checked_add(stride.checked_mul(capacity)?)?;
    let offset = item.checked_sub(items)?;
    if offset % stride != 0 || offset / stride >= capacity {
        return None;
    }
    Some(offset / stride)
}

/// Resolve a verified creation receipt without scanning unrelated entities.
///
/// # Safety
/// Use only on the game thread outside the native lock. The caller must hold
/// an engine lifetime proof that this exact incarnation reached the active
/// pool and cannot be freed/reused through this call. A raw callback pointer
/// carried to a later tick is not such a proof.
#[allow(dead_code)]
pub(crate) unsafe fn guid_for_created(kind: CreatedKind, item: usize) -> Option<Guid> {
    let base = title()?;
    let which = match kind { CreatedKind::Ped => PEDS, CreatedKind::Vehicle => VEHICLES };
    let entry = base.checked_add(POOLS + which * 8)?;
    if !readable(entry, size_of::<usize>()) {
        return None;
    }
    // SAFETY: title() verified the three entry points. The caller guarantees
    // thread and incarnation; the lock protects the active pool and flags.
    unsafe {
        let lock: extern "system" fn(usize) = std::mem::transmute(base + LOCK.0);
        let unlock: extern "system" fn(usize) = std::mem::transmute(base + UNLOCK.0);
        let guid_of: extern "system" fn(usize, *mut u64, u32) = std::mem::transmute(base + GUID_OF.0);
        lock(base + NATIVE_LOCK);
        let out = (|| {
            let pool = (entry as *const usize).read();
            if pool % std::mem::align_of::<usize>() != 0 || !readable(pool, 52) { return None; }
            let items = (pool as *const usize).read();
            let stride = ((pool + 8) as *const u32).read() as usize;
            let capacity = ((pool + 12) as *const u32).read() as usize;
            let flags = ((pool + 40) as *const usize).read();
            let mask = ((pool + 48) as *const u32).read();
            let slot = item_slot(items, stride, capacity, item)?;
            let flag = flags.checked_add(slot.checked_mul(size_of::<u32>())?)?;
            if mask == 0 || flags == 0 || flag % std::mem::align_of::<u32>() != 0 || !readable(flag, size_of::<u32>())
                || (flag as *const u32).read() & mask != mask
            {
                return None;
            }
            if !readable(item, size_of::<usize>()) { return None; }
            let mut words = [0u64; 2];
            guid_of(item, words.as_mut_ptr(), 2);
            let guid = Guid { low: words[0], high: words[1] };
            guid.is_some().then_some(guid)
        })();
        unlock(base + NATIVE_LOCK);
        out
    }
}

#[cfg(test)]
#[test]
fn checked_pool_slot_requires_an_exact_bounded_item_base() {
    assert_eq!(item_slot(0x20000, 0x80, 3, 0x20100), Some(2));
    assert_eq!(item_slot(0x20000, 0x80, 3, 0x20101), None);
    assert_eq!(item_slot(0x20000, 0x80, 3, 0x20180), None);
    assert_eq!(item_slot(0x20000, 0x80, 3, 0x10000), None);
    assert_eq!(item_slot(0x20000, 0, 3, 0x20000), None);
    assert_eq!(item_slot(0x20000, 0x80, MOST + 1, 0x20000), None);
    assert_eq!(item_slot(usize::MAX - 16, 0x80, 3, usize::MAX - 16), None);
}

/// Whether `n` bytes at `at` can be read: a byte of each page is.
pub fn readable(at: usize, n: usize) -> bool {
    let Some(last) = at.checked_add(n.saturating_sub(1)).filter(|&l| l < 0x7FFF_FFFF_0000) else { return false };
    let byte = |at| copy(at, &mut [0]);
    byte(at) && (at / 4096 + 1..=last / 4096).all(|page| byte(page * 4096))
}

#[cfg(test)]
#[test]
fn memory_is_asked_about_a_page_at_a_time_and_quickly() {
    // SAFETY: address space of our own: three pages, the last not committed.
    let p = unsafe {
        let p = VirtualAlloc(std::ptr::null(), 3 * 4096, 0x2000, 1) as usize;
        assert!(p != 0 && !VirtualAlloc(p as *const _, 2 * 4096, 0x1000, 4).is_null());
        p
    };
    assert!(readable(p, 1) && readable(p + 4095, 2) && readable(p + 8, 2 * 4096 - 8));
    assert!(!readable(p, 2 * 4096 + 1) && !readable(p + 2 * 4096, 1) && !readable(p + 4096, 2 * 4096));
    assert!(!readable(0, 8) && !readable(0x10, 8) && !readable(usize::MAX - 3, 8) && !readable(0x7FFF_FFFF_FFF0, 8));
    assert!(holds(p, &[0; 8]) && !holds(p, &[1; 8]) && !holds(p + 2 * 4096 - 4, &[0; 8]));
    // In the middle of 4 GB, as in the title's heaps: not a walk of it.
    // SAFETY: as above.
    let big = unsafe { VirtualAlloc(std::ptr::null(), 4 << 30, 0x3000, 4) } as usize;
    if big != 0 {
        let started = std::time::Instant::now();
        assert!((0..1000).all(|i| readable(big + (i << 21), 8)));
        assert!(started.elapsed().as_millis() < 500, "{:?}", started.elapsed());
    }
}
