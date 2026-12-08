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
}

fn query(at: usize) -> Option<Region> {
    // SAFETY: an all-zero Region is a value; the call only fills it.
    let mut r: Region = unsafe { std::mem::zeroed() };
    // SAFETY: VirtualQuery reads no memory at `at`.
    let n = unsafe { VirtualQuery(at as *const u8, (&raw mut r).cast(), size_of::<Region>()) };
    (n != 0).then_some(r)
}

fn holds(at: usize, code: &[u8; 8]) -> bool {
    let readable = query(at).is_some_and(|r| r.state == 0x1000 && r.protect & 0x101 == 0 && at + 8 <= r.base + r.size);
    // SAFETY: committed and readable, as just asked.
    readable && unsafe { std::slice::from_raw_parts(at as *const u8, 8) } == code
}

/// Where the title is mapped, if it is the build these addresses are for.
fn title() -> Option<usize> {
    static BASE: OnceLock<Option<usize>> = OnceLock::new();
    *BASE.get_or_init(|| {
        let mut at = 0x1_0000;
        let mut last = 0;
        while let Some(r) = query(at) {
            if r.state != 0x1_0000 && r.allocation != last {
                last = r.allocation;
                if [LOCK, UNLOCK, GUID_OF].iter().all(|(rva, code)| holds(last + rva, code)) {
                    return Some(last);
                }
            }
            at = r.base.checked_add(r.size)?;
        }
        None
    })
}

/// Every ped there is; `None` on a build this does not know.
pub fn peds() -> Option<Vec<Guid>> {
    let base = title()?;
    let mut found = Vec::new();
    // SAFETY: the code at the three functions is this build's; the pool's
    // layout is read under the lock natives take, and bounded.
    unsafe {
        let lock: extern "system" fn(usize) = std::mem::transmute(base + LOCK.0);
        let unlock: extern "system" fn(usize) = std::mem::transmute(base + UNLOCK.0);
        let guid_of: extern "system" fn(usize, *mut u64, u32) = std::mem::transmute(base + GUID_OF.0);
        lock(base + NATIVE_LOCK);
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
                let g = Guid { low: guid[0], high: guid[1] };
                if g.is_some() {
                    found.push(g);
                }
            }
        }
        unlock(base + NATIVE_LOCK);
    }
    Some(found)
}
