//! Takes the story's mission markers off the map (the pink "D" for the
//! first mission, its blip on the minimap and the pause map).
//!
//! Those markers are not script blips. The title keeps a list of map-icon
//! records and, every frame, makes or refreshes the blip of each one whose
//! "shown" flag (record +10h) is set; a removed blip comes straight back.
//! Record +11h draws it too (as a dark marker on the minimap) while it is
//! non-zero. A
//! record's +0 points at its definition, whose first word is the marker's
//! id (`0x03DA4607` for the first mission). So the mod clears the flag of
//! the records whose id is in [`MARKERS`] and marks their blip for removal
//! (blip record +14Ah; the title frees those at its next update).
//!
//! It needs the title's image; mods are not told where it is, so it is
//! found by its PE header (this build's size and time stamp). On any other
//! build it does nothing.

use std::sync::atomic::{AtomicUsize, Ordering};

/// Marker ids of the story's missions (the first word of a map-icon
/// record's definition, also at +C8h of the blip it makes).
pub const MARKERS: &[u32] = &[0x03DA_4607];

/// This build of the title: `SizeOfImage` and `TimeDateStamp`.
const IMAGE_SIZE: u32 = 0x0B06_D000;
const TIME_STAMP: u32 = 0x6AF7_83D4;

/// `lock(&native_lock)`, `unlock(&native_lock)` and the lock.
const LOCK: usize = 0x4B40;
const UNLOCK: usize = 0x4D9_DAB0;
const NATIVE_LOCK: usize = 0xAAD_44E0;

/// The map-icon lists: (head, next link in a record). The title moves
/// records between the two as it updates them.
const ICON_LISTS: [(usize, usize); 2] = [(0x9E2_50F0, 0x58), (0x9E2_5108, 0x68)];
/// The record's two "drawn" bytes (+10h the blip, +11h the minimap marker).
const ICON_SHOWN_AT: usize = 0x10;

/// The blip store: +0 items, +8 item size, +0Ch slots, +28h per-slot
/// flags, +30h in-use mask. A blip's +C8h is its marker id, +14Ah its
/// "remove" byte.
const BLIP_POOL: usize = 0x7BC_6828;
const BLIP_MARKER_AT: usize = 0xC8;
const BLIP_REMOVE_AT: usize = 0x14A;

static BASE: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" {
    fn VirtualQuery(at: *const u8, info: *mut MemoryInfo, size: usize) -> usize;
    fn GetModuleHandleA(name: *const u8) -> usize;
}

#[repr(C)]
#[derive(Default)]
struct MemoryInfo {
    base: usize,
    allocation_base: usize,
    allocation_protect: u32,
    partition: u16,
    size: usize,
    state: u32,
    protect: u32,
    kind: u32,
}

const MEM_COMMIT: u32 = 0x1000;
const READABLE: u32 = 0x02 | 0x04 | 0x08 | 0x20 | 0x40 | 0x80;

/// Whether the readable page at `base` starts with this build's PE header.
unsafe fn is_title(base: usize) -> bool {
    unsafe {
        if (base as *const u16).read() != 0x5A4D {
            return false;
        }
        let pe = ((base + 0x3C) as *const u32).read() as usize;
        pe < 0xF00
            && ((base + pe) as *const u32).read() == 0x4550
            && ((base + pe + 8) as *const u32).read() == TIME_STAMP
            && ((base + pe + 0x50) as *const u32).read() == IMAGE_SIZE
    }
}

/// The title's base: a committed, readable region that starts with this
/// build's PE header. 0 if there is none. By the name larp gives it, or else
/// by a walk of all memory, which can take long in a full game.
fn find_title() -> usize {
    // SAFETY: a loaded module by its name; its first page is readable.
    let named = unsafe { GetModuleHandleA(c"larp-image-b99f876b74d4a77f.dll".as_ptr().cast()) };
    if named != 0 && unsafe { is_title(named) } {
        return named;
    }
    let mut at = 0x1_0000usize;
    let mut info = MemoryInfo::default();
    while at < 0x7FFF_FFFF_0000 {
        // SAFETY: a query of our own address space into our buffer.
        if unsafe { VirtualQuery(at as *const u8, &mut info, std::mem::size_of::<MemoryInfo>()) } == 0 {
            break;
        }
        let base = info.base;
        if info.state == MEM_COMMIT && info.protect & READABLE != 0 && info.protect & 0x100 == 0 && info.size >= 0x1000 {
            // SAFETY: the first page of a committed, readable region.
            if unsafe { is_title(base) } {
                return base;
            }
        }
        at = base + info.size.max(0x1000);
    }
    0
}

/// The title's base, found once.
fn base() -> usize {
    let b = BASE.load(Ordering::Relaxed);
    if b != 0 {
        return b;
    }
    let b = find_title();
    BASE.store(if b == 0 { 1 } else { b }, Ordering::Relaxed);
    b
}

/// Hides the markers in [`MARKERS`]: (records switched off, blips removed),
/// or `None` if the title is not this build.
pub fn hide() -> Option<(u32, u32)> {
    let base = base();
    if base <= 1 {
        return None;
    }
    let mut records = 0;
    let mut blips = 0;
    // SAFETY: the title's own structures, read and written on the game
    // thread under the title's native lock, the way its natives do.
    unsafe {
        let lock: extern "system" fn(usize) = std::mem::transmute(base + LOCK);
        let unlock: extern "system" fn(usize) = std::mem::transmute(base + UNLOCK);
        lock(base + NATIVE_LOCK);
        for (head, next_at) in ICON_LISTS {
            let mut record = ((base + head) as *const usize).read();
            let mut steps = 0;
            while record != 0 && steps < 20_000 {
                let definition = (record as *const usize).read();
                if definition != 0 && MARKERS.contains(&(definition as *const u32).read()) {
                    let shown = (record + ICON_SHOWN_AT) as *mut u16;
                    if shown.read_unaligned() != 0 {
                        shown.write_unaligned(0);
                        records += 1;
                    }
                }
                record = ((record + next_at) as *const usize).read();
                steps += 1;
            }
        }
        let pool = ((base + BLIP_POOL) as *const usize).read();
        if pool != 0 {
            let items = (pool as *const usize).read();
            let size = ((pool + 8) as *const u32).read() as usize;
            let slots = ((pool + 0xC) as *const u32).read() as usize;
            let flags = ((pool + 0x28) as *const usize).read();
            let mask = ((pool + 0x30) as *const u32).read();
            for i in 0..slots.min(1 << 16) {
                if mask & !((flags + 4 * i) as *const u32).read() != 0 {
                    continue;
                }
                let item = items + size * i;
                if MARKERS.contains(&((item + BLIP_MARKER_AT) as *const u32).read()) {
                    let remove = (item + BLIP_REMOVE_AT) as *mut u8;
                    if remove.read() == 0 {
                        remove.write(1);
                        blips += 1;
                    }
                }
            }
        }
        unlock(base + NATIVE_LOCK);
    }
    Some((records, blips))
}
