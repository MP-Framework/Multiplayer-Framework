//! Players' clothes. Each game reads what its own player wears and sends the
//! items' hashes; the others dress that player's puppet in them.
//!
//! Reading the inventory and putting an item on are title functions with no
//! native, so this works on the one build they were found in and does
//! nothing on another.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use larp_mod_api::natives as n;
use larp_mod_api::{Args, Guid, Mod, game};

/// The build: its headers' time stamp and image size.
const STAMP: u32 = 0x6af7_83d4;
const SIZE: u32 = 0x0b06_d000;

const LOCK: usize = 0x4B40;
const UNLOCK: usize = 0x4D9_DAB0;
const NATIVE_LOCK: usize = 0xAAD_44E0;
const PED_OBJECT: usize = 0x526_E340;
const INVENTORY: usize = 0x4D_D470;
const DESCRIBE: usize = 0x1A6_7930;
const PUT_ON: usize = 0x279_7AE0;
/// Each function's first bytes, so a different or patched title is left alone.
const FIRST_BYTES: [(usize, [u8; 8]); 4] = [
    (PED_OBJECT, [0x56, 0x48, 0x83, 0xec, 0x20, 0xe8, 0x86, 0x8f]),
    (INVENTORY, [0x48, 0x83, 0xec, 0x28, 0xe8, 0x17, 0x00, 0x00]),
    (DESCRIBE, [0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28]),
    (PUT_ON, [0x56, 0x57, 0x48, 0x81, 0xec, 0x98, 0x00, 0x00]),
];

/// The most items sent or put on.
const MOST: usize = 32;
/// A puppet is looked over this often, and items not on yet are tried again.
const AGAIN: Duration = Duration::from_secs(3);

unsafe extern "system" {
    fn VirtualQuery(at: *const u8, info: *mut [usize; 6], size: usize) -> usize;
    fn ReadProcessMemory(process: isize, at: *const u8, to: *mut u8, size: usize, got: *mut usize) -> i32;
}

/// The value at `at`, if it can be read. `ReadProcessMemory` on ourselves
/// fails on a bad address. (Asking `VirtualQuery` first cost most of a
/// second per look at an inventory in the title's address space.)
fn read<T: Copy>(at: usize) -> Option<T> {
    if at < 0x10000 {
        return None;
    }
    let mut value = std::mem::MaybeUninit::<T>::uninit();
    let mut got = 0usize;
    // SAFETY: copies into a buffer of T's size; -1 is this process.
    let ok = unsafe { ReadProcessMemory(-1, at as *const u8, value.as_mut_ptr().cast(), size_of::<T>(), &mut got) };
    // SAFETY: all of it was written; T is plain data here.
    (ok != 0 && got == size_of::<T>()).then(|| unsafe { value.assume_init() })
}

/// The title's image, found by its headers.
fn base() -> Option<usize> {
    static BASE: OnceLock<Option<usize>> = OnceLock::new();
    *BASE.get_or_init(|| {
        let mut at = 0x10000usize;
        let mut info = [0usize; 6];
        // SAFETY: walks the address space by asking about it.
        while unsafe { VirtualQuery(at as *const u8, &mut info, size_of_val(&info)) } != 0 {
            let (start, allocation, region) = (info[0], info[1], info[3]);
            if start == allocation && read::<u16>(start) == Some(0x5A4D) {
                let pe = start + read::<u32>(start + 0x3C).unwrap_or(0).min(0x300) as usize;
                if read::<u32>(pe) == Some(0x4550) && read::<u32>(pe + 8) == Some(STAMP) && read::<u32>(pe + 24 + 56) == Some(SIZE) {
                    return FIRST_BYTES.iter().all(|(rva, bytes)| read::<[u8; 8]>(start + rva) == Some(*bytes)).then_some(start);
                }
            }
            at = start.checked_add(region)?;
        }
        None
    })
}

/// Calls `title+rva` under the native lock.
///
/// # Safety
/// `rva` is a function of this build and `a` what it takes.
unsafe fn call(base: usize, rva: usize, a: [u64; 6]) -> u64 {
    // SAFETY: the caller's.
    unsafe {
        let lock: extern "system" fn(usize) = std::mem::transmute(base + LOCK);
        let unlock: extern "system" fn(usize) = std::mem::transmute(base + UNLOCK);
        let f: extern "system" fn(u64, u64, u64, u64, u64, u64) -> u64 = std::mem::transmute(base + rva);
        lock(base + NATIVE_LOCK);
        let r = f(a[0], a[1], a[2], a[3], a[4], a[5]);
        unlock(base + NATIVE_LOCK);
        r
    }
}

fn ped_object(base: usize, ped: Guid) -> Option<usize> {
    let guid = ped;
    // SAFETY: the title's lookup of a ped by its guid (16 bytes).
    let object = unsafe { call(base, PED_OBJECT, [(&raw const guid) as u64, 0, 0, 0, 0, 0]) } as usize;
    read::<[u8; 160]>(object).map(|_| object)
}

fn wearing(m: &Mod, ped: Guid, item: u32) -> bool {
    m.call(n::_IS_PED_WEARING_CLOTHING_ITEM, &Args::new().guid(ped).hash(item)).is_some_and(|r| r.bool())
}

/// What `ped` wears: its inventory's equipped items that it has on, sorted.
pub fn worn(m: &Mod, ped: Guid) -> Vec<u32> {
    let mut items = Vec::new();
    let Some(base) = base() else { return items };
    let Some(handle) = ped_object(base, ped).and_then(|o| read::<u32>(o + 156)) else { return items };
    // SAFETY: the title's lookup of a ped's inventory by its handle.
    let inventory = unsafe { call(base, INVENTORY, [u64::from(handle), 0, 0, 0, 0, 0]) } as usize;
    if inventory == 0 {
        return items;
    }
    for set in 0..8 {
        let Some(s) = read::<usize>(inventory + 112 + 8 * set) else { continue };
        let (Some(array), Some(count)) = (read::<usize>(s + 8), read::<u16>(s + 16)) else { continue };
        if count > 512 {
            continue;
        }
        for i in 0..usize::from(count) {
            let Some(item) = read::<usize>(array + 8 * i) else { continue };
            // Bit 0 of the flags: equipped.
            if read::<u8>(item + 68).is_some_and(|f| f & 1 != 0)
                && let Some(hash) = read::<usize>(item + 56).and_then(|d| read::<u32>(d + 8))
                && items.len() < MOST
                && wearing(m, ped, hash)
            {
                items.push(hash);
            }
        }
    }
    items.sort_unstable();
    items
}

fn put_on(base: usize, object: usize, item: u32) {
    let mut description = [0u32; 4];
    // SAFETY: fills the 12-byte description of an item.
    unsafe { call(base, DESCRIBE, [description.as_mut_ptr() as u64, u64::from(item), 0, 0, 0, 0]) };
    if description[0] == 0 {
        return;
    }
    description[2] = description[2] & 0xFF00_FFFF | 0x000F_0000;
    let (mut out, list) = ([0u32; 4], [0u64; 4]);
    // SAFETY: as the title's own mask code calls it, with buffers of ours.
    unsafe { call(base, PUT_ON, [out.as_mut_ptr() as u64, object as u64, 1, description.as_ptr() as u64, 0, list.as_ptr() as u64]) };
}

/// What a puppet was last dressed in.
#[derive(Debug, Default)]
pub struct Dressed {
    ped: Option<Guid>,
    items: Vec<u32>,
    checked: Option<Instant>,
    said: Option<Instant>,
    tries: u32,
}

impl Dressed {
    /// How many items it was dressed in.
    pub fn count(&self) -> usize {
        self.items.len()
    }
}

/// Dresses `ped` in `items`, and takes off what it was given before that
/// its player no longer wears.
pub fn dress(m: &Mod, dressed: &mut Dressed, ped: Guid, items: &[u32]) {
    let same = dressed.ped == Some(ped) && dressed.items == items;
    if same && dressed.checked.is_some_and(|at| at.elapsed() < AGAIN) {
        return;
    }
    let Some(base) = base() else {
        static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !items.is_empty() && !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
            crate::stats::event(format!("ev=outfit_nobuild want={}", items.len()));
        }
        return;
    };
    let Some(object) = ped_object(base, ped) else { return };
    // A ped just made is still putting its own clothes on: leave it a moment.
    if dressed.ped != Some(ped) {
        *dressed = Dressed { ped: Some(ped), items: Vec::new(), checked: Some(Instant::now() - AGAIN + Duration::from_secs(1)), said: None, tries: 0 };
        return;
    }
    for &old in dressed.items.iter().filter(|old| !items.contains(old)) {
        m.call(n::_REMOVE_CLOTHING_ITEM_FROM_PED, &Args::new().guid(ped).hash(old));
    }
    let mut put = 0;
    for &item in items.iter().take(MOST) {
        if !wearing(m, ped, item) {
            put_on(base, object, item);
            put += 1;
        }
    }
    if !same && !items.is_empty() {
        let on = items.iter().take(MOST).filter(|i| wearing(m, ped, **i)).count();
        crate::stats::event(format!("ev=outfit_dressed want={} put={put} on={on}", items.len().min(MOST)));
    }
    if put > 0 && !same {
        m.log(&format!("outfit: dressing a puppet in {put} items"));
    }
    // What is still not on after the tries: says which item the title refuses.
    let missing: Vec<String> = items.iter().take(MOST).filter(|i| !wearing(m, ped, **i)).map(|i| format!("{i:08x}")).collect();
    if !missing.is_empty() && dressed.said.is_none_or(|at| at.elapsed() > Duration::from_secs(10)) && dressed.tries < 6 {
        dressed.said = Some(Instant::now());
        dressed.tries += 1;
        crate::stats::event(format!("ev=outfit_missing n={} of={} try={}", missing.len(), items.len().min(MOST), dressed.tries));
        m.log(&format!("outfit: still not on after try {}: {}", dressed.tries, missing.join(" ")));
    }
    dressed.items = items.to_vec();
    dressed.checked = Some(Instant::now());
}

/// Our player's clothes, to send when they change.
static SENT: Mutex<(Option<Instant>, Option<Vec<u32>>)> = Mutex::new((None, None));

/// A new connection: the server knows nothing of our clothes.
pub fn reset() {
    *SENT.lock().unwrap_or_else(|e| e.into_inner()) = (None, None);
}

/// Our player's clothes if they are to be sent now. The first of a
/// connection is sent even when empty: it asks the server for the others'.
pub fn changed(m: &Mod) -> Option<Vec<u32>> {
    let mut sent = SENT.lock().unwrap_or_else(|e| e.into_inner());
    if sent.0.is_some_and(|at| at.elapsed() < Duration::from_secs(2)) {
        return None;
    }
    sent.0 = Some(Instant::now());
    let now = worn(m, game::player_ped(m)?);
    (sent.1.as_ref() != Some(&now)).then(|| {
        crate::stats::event(format!("ev=outfit_read items={} build_ok={}", now.len(), u8::from(base().is_some())));
        sent.1 = Some(now.clone());
        now
    })
}

/// `mod sixm outfit`.
pub fn report(m: &Mod) -> String {
    if base().is_none() {
        return "clothes are not synced on this build of the game".into();
    }
    let list = |items: Vec<u32>| items.iter().map(|i| format!("{i:08x}")).collect::<Vec<_>>().join(" ");
    game::player_ped(m).map_or("no player".into(), |p| format!("you wear: {}", list(worn(m, p))))
}
