//! Read-only exact-build diagnostic: the factory paint variation *selector*, not RGB.
//! Only call on the game/script thread for a locally obtained vehicle GUID, never
//! from the renderer or while already holding the script-native lock.
//! Do not use this byte alone to overwrite any replica's appearance.

use larp_mod_api::Guid;

const RESOLVE: usize = 0x00d3_5050;
const LOCK: usize = 0x4b40;
const UNLOCK: usize = 0x04d9_dab0;
const NATIVE_LOCK: usize = 0x0aad_44e0;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadProcessMemory(process: isize, at: *const u8, to: *mut u8, size: usize, got: *mut usize) -> i32;
}

// Only copies bytes from our own process. A stale/unmapped address is unknown.
fn bytes<const N: usize>(at: usize) -> Option<[u8; N]> {
    if at < 0x10000 || at.checked_add(N).is_none() { return None; }
    let mut out = [0; N];
    let mut got = 0;
    let ok = unsafe { ReadProcessMemory(-1, at as *const u8, out.as_mut_ptr(), N, &mut got) };
    (ok != 0 && got == N).then_some(out)
}
fn ptr(at: usize) -> Option<usize> {
    let p = usize::from_le_bytes(bytes(at)?);
    (p >= 0x10000).then_some(p)
}
fn supported(base: usize) -> bool {
    let Some(pe) = base.checked_add(0x3c).and_then(bytes::<4>).map(u32::from_le_bytes)
        .filter(|off| *off <= 0x300).and_then(|off| base.checked_add(off as usize))
        else { return false; };
    if bytes::<2>(base) != Some(*b"MZ") || bytes::<4>(pe) != Some(*b"PE\0\0")
        || bytes::<4>(pe+8) != Some(0x6af7_83d4u32.to_le_bytes())
        || bytes::<4>(pe+80) != Some(0x0b06_d000u32.to_le_bytes()) { return false; }
    // Source GUID lookup and component reader; per-instance context mapping;
    // palette fallback selector load. pool::title independently checks lock pair.
    [(RESOLVE, [0x56,0x48,0x83,0xec,0x20,0xe8,0x76,0x22]),
     (0x04e6_8150,[0x89,0xc8,0x25,0,0,0x3e,0,0x3d]),
     (0x0030_0273,[0x8b,0x8e,0x9c,0,0,0,0xe8,0x42]),
     (0x01a1_fec0,[0x48,0x83,0xec,0x28,0xe8,0x87,0x82,0x44]),
     (0x0377_688b,[0x0f,0xb6,0x50,0x51,0xe8,0xdc,0x38,0x98]),
     (0x04ab_3603,[0xe8,0x48,0x1a,0x28,0xfc,0x48,0x85,0xc0])]
        .iter().all(|(off, expected)| base.checked_add(*off).and_then(bytes::<8>) == Some(*expected))
}

pub(super) fn catalog_supported() -> bool {
    let Some(base) = crate::pool::title() else { return false };
    supported(base)
        && base.checked_add(0x04a8_58d0).and_then(bytes::<8>)
            == Some([0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x83, 0x79])
        && base.checked_add(0x04aa_dd78).and_then(bytes::<8>)
            == Some([0x41, 0x89, 0x07, 0xb0, 0x01, 0x81, 0xe1, 0xff])
}

// Mirrors the reads of 0x04e68150 without calling it on a missing ECS table.
// That getter uses a u32 indexed mapping, then component slot 0x1e.
fn index_in_map(id: u32, stride: u32) -> Option<usize> {
    if (id & 0x003e_0000) != 0x0004_0000 || stride <= 0x1e { return None; }
    (id & 0x0001_ffff).checked_mul(stride)?.checked_add(0x1e).map(|v| v as usize)
}
fn appearance_at(base: usize, entity: usize) -> Option<(u8, Option<u32>)> {
    // Specific type-2 vehicle render path at 0x00300253, not a shared model.
    if bytes::<1>(entity.checked_add(0x30)?)? != [2] { return None; }
    let id = u32::from_le_bytes(bytes(entity.checked_add(0x9c)?)?);
    let stride = u32::from_le_bytes(bytes(base.checked_add(0x0abb_dfe4)?)?);
    let map = ptr(base.checked_add(0x0abb_dff0)?)?;
    let slot = index_in_map(id, stride)?.checked_mul(2)?;
    let idx = u16::from_le_bytes(bytes(map.checked_add(slot)?)?);
    if idx == u16::MAX { return None; }
    let desc = ptr(base.checked_add(0x0abb_e000)?)?;
    let array = ptr(desc.checked_add(0x1e0)?)?;
    let size = usize::from_le_bytes(bytes(desc.checked_add(0x1e8)?)?);
    if size <= 0x61 { return None; }
    let component = array.checked_add((idx as usize).checked_mul(size)?)?;
    // 0x01a1fec0 returns component+0x10. The renderer reads context+0x51
    // ONLY on the factory fallback; an overridden material may ignore this.
    let selector = bytes::<1>(component.checked_add(0x61)?)?[0];
    let kit = if size >= 0x2e4 {
        component.checked_add(0x2e0).and_then(bytes::<4>).map(u32::from_le_bytes)
            .filter(|v| *v != 0 && *v != u32::MAX)
    } else { None };
    Some((selector, kit))
}

#[repr(C, align(16))]
struct GuidWords([u64; 2]);

/// For the F8 paint diagnostic only. Raw 0 and 255 remain visible; neither is
/// interpreted as a colour. There are no writes, renderer hooks or breakpoints.
pub(super) fn factory_selector(car: Guid) -> Option<u8> {
    appearance(car).map(|(selector, _)| selector)
}

pub(super) fn fitted_kit(car: Guid) -> Option<u32> {
    appearance(car)?.1
}

fn appearance(car: Guid) -> Option<(u8, Option<u32>)> {
    if car.low == 0 { return None; }
    let base = crate::pool::title()?;
    if !supported(base) { return None; }
    let words = GuidWords([car.low, car.high]);
    // Same native lock and Guid-by-reference resolver used by 0x04a82780 /
    // 0x04ab35e0. No logging, callbacks, allocation or suspension under lock.
    unsafe {
        let lock: extern "system" fn(usize) = std::mem::transmute(base.checked_add(LOCK)?);
        let unlock: extern "system" fn(usize) = std::mem::transmute(base.checked_add(UNLOCK)?);
        let resolve: extern "system" fn(*const GuidWords) -> usize = std::mem::transmute(base.checked_add(RESOLVE)?);
        let token = base.checked_add(NATIVE_LOCK)?;
        lock(token);
        let entity = resolve(&words);
        let result = if entity < 0x10000 { None } else { appearance_at(base, entity) };
        unlock(token);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::index_in_map;
    #[test]
    fn only_known_vehicle_kind_and_valid_non_overflowing_slot() {
        assert_eq!(index_in_map(0x40003, 0x40), Some(3 * 0x40 + 0x1e));
        assert_eq!(index_in_map(0x60003, 0x40), None);
        assert_eq!(index_in_map(0x40003, 0x1e), None);
        assert_eq!(index_in_map(0x5ffff, u32::MAX), None);
    }
}


/// Resolve the receiver's own catalog item to the same metadata field the
/// vehicle slot reader compares. No opaque network bytes become pointers.
pub(super) fn catalog_slot(item: u32) -> Option<u32> {
    let base = crate::pool::title()?;
    if !catalog_supported() || item == 0 || item == u32::MAX
        || base.checked_add(0x0124_4e09).and_then(bytes::<8>)
            != Some([0x49, 0x8b, 0x45, 0x10, 0x8b, 0x48, 0x0c, 0xe8])
    { return None; }
    // Only bounded arithmetic and read-only copies under the native lock.
    unsafe {
        let lock: extern "system" fn(usize) = std::mem::transmute(base.checked_add(LOCK)?);
        let unlock: extern "system" fn(usize) = std::mem::transmute(base.checked_add(UNLOCK)?);
        let token = base.checked_add(NATIVE_LOCK)?;
        lock(token);
        let result = (|| {
            let cat = ptr(base.checked_add(0x0ab8_3eb8)?)?;
            if bytes::<2>(cat.checked_add(0x20)?)? != [1, 0] { return None; }
            let list = ptr(cat.checked_add(0x18)?)?;
            let db = ptr(base.checked_add(0x0ab8_3ec0)?)?;
            let count = u32::from_le_bytes(bytes(cat.checked_add(0x14)?)?) as usize;
            if count == 0 || count > 1_000_000 { return None; }
            let (mut lo, mut hi) = (0, count);
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                let offset = u32::from_le_bytes(bytes(list.checked_add(mid.checked_mul(4)?)?)?) as usize;
                if offset == 0 { return None; }
                let entry = db.checked_add(offset)?;
                let key = u32::from_le_bytes(bytes(entry.checked_add(0x20)?)?);
                match key.cmp(&item) {
                    std::cmp::Ordering::Less => lo = mid + 1,
                    std::cmp::Ordering::Greater => hi = mid,
                    std::cmp::Ordering::Equal => {
                        if bytes::<1>(entry.checked_add(0x19)?)? != [1] { return None; }
                        let metadata = ptr(entry.checked_add(0x10)?)?;
                        return Some(u32::from_le_bytes(bytes(metadata.checked_add(0x0c)?)?));
                    }
                }
            }
            None
        })();
        unlock(token);
        result
    }
}

pub(super) fn writer_supported() -> bool {
    let Some(base) = crate::pool::title() else { return false };
    catalog_supported()
        && base.checked_add(0x04ab_e032).and_then(bytes::<8>)
            == Some([0xe8, 0x19, 0xa1, 0x3a, 0, 0x48, 0x89, 0xc1])
        && base.checked_add(0x04a7_e3ba).and_then(bytes::<8>)
            == Some([0x8b, 0x50, 0x10, 0xc5, 0xf8, 0x29, 0x01, 0xe8])
}