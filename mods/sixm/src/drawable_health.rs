//! Passive, bounded samples of the drawable pool. Never call a title function
//! or walk a free list while another thread may be changing it.

// Consumer, pool constructor and producer: reject any other layout.
const SIGNATURES: &[(usize, &[u8])] = &[
    (0x142_6FEC, &[0x48, 0x8B, 0x0D, 0x55, 0x98, 0xBB, 0x07]),
    (0x142_7030, &[0xF0, 0xFF, 0x41, 0x10]),
    (0x16C_BEC1, &[0x48, 0x89, 0x06, 0x89, 0x5E, 0x08, 0x89, 0x7E, 0x0C]),
    (0x590_59A1, &[0x41, 0xB8, 0x00, 0x07, 0x00, 0x00]),
];
const LONGEST: usize = 16;
const POOL: usize = 0x8FE_0848;
const EMPTY: u32 = 0x1FFFE;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadProcessMemory(h: isize, src: *const u8, dst: *mut u8, len: usize, copied: *mut usize) -> i32;
}

fn read(at: usize, dst: &mut [u8]) -> bool {
    if at < 0x10000 || at.checked_add(dst.len()).is_none() { return false; }
    let mut copied = 0;
    // SAFETY: -1 is the current process. Windows validates the source page,
    // including concurrent unmaps; dst and copied live through the call.
    unsafe {
        ReadProcessMemory(-1, at as *const u8, dst.as_mut_ptr(), dst.len(), &mut copied) != 0
            && copied == dst.len()
    }
}

fn pointer(at: usize) -> Option<usize> {
    let mut buf = [0; size_of::<usize>()];
    read(at, &mut buf).then(|| usize::from_ne_bytes(buf))
}

#[derive(Debug, PartialEq)]
struct Slots { used: u32, capacity: u32 }

fn slots(buf: &[u8; 52]) -> Option<Slots> {
    let word = |at: usize| u32::from_le_bytes(buf[at..at + 4].try_into().unwrap());
    let present = |at: usize| buf[at..at + 8].iter().any(|&b| b != 0);
    let (capacity, used, head) = (word(12), word(16), word(32));
    // Allocation and release adjust head and used separately. Don't report
    // inconsistent observations, uninitialized pools or impossible counts.
    if !present(0) || !present(40) || word(8) != 1792 || word(48) != 0x1FFFF
        || capacity == 0 || capacity > EMPTY || used > capacity
        || (head != EMPTY && head >= capacity) || (head == EMPTY) != (used == capacity)
    { return None; }
    Some(Slots { used, capacity })
}

/// The pool's numbers as an event line, or why they can't be read.
fn read_slots() -> Result<Slots, String> {
    // SAFETY: the exact image name is NUL-terminated. No title code is run.
    let base = unsafe { super::GetModuleHandleA(super::IMAGE.as_ptr()) };
    if base == 0 { return Err("the title's image isn't loaded".into()); }
    for &(rva, expected) in SIGNATURES {
        let mut bytes = [0u8; LONGEST];
        let dst = &mut bytes[..expected.len()];
        if !read(base + rva, dst) { return Err(format!("title+{rva:x} can't be read")); }
        if dst != expected { return Err(format!("title+{rva:x} is {dst:02x?}, not {expected:02x?}")); }
    }
    let global = base + POOL;
    let p = pointer(global).filter(|&p| p != 0).ok_or("no pool yet")?;
    let mut buf = [0; 52];
    if !read(p, &mut buf) || pointer(global) != Some(p) { return Err("the pool moved".into()); }
    let s = slots(&buf).ok_or_else(|| format!("the pool's header doesn't add up: {buf:02x?}"))?;
    Ok(s)
}

pub(super) fn sample() -> Result<String, String> {
    let s = read_slots()?;
    // The allocation site chooses its heap through thread-local state.
    // System RAM, process working set and this pool are not that heap.
    Ok(format!("ev=drawable_health used={} capacity={} slots_left={} heap_known=0",
        s.used, s.capacity, s.capacity - s.used))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pressure { Normal, PlayersOnly, Hold }

fn pressure(last: Pressure, free: u32) -> Pressure {
    // Counts are drawable records, not an assumed number of cars. Keep an
    // extra band for arrivals and hysteresis for ordinary traffic churn.
    if free <= 20 || (last == Pressure::Hold && free < 26) { Pressure::Hold }
    else if free <= 40 || (last != Pressure::Normal && free < 46) { Pressure::PlayersOnly }
    else { Pressure::Normal }
}

pub(super) fn admits(player: bool) -> bool {
    use std::{sync::Mutex, time::{Duration, Instant}};
    static CACHE: Mutex<(Option<Instant>, Pressure)> = Mutex::new((None, Pressure::Normal));
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if c.0.is_none_or(|t| t.elapsed() >= Duration::from_millis(100)) {
        c.0 = Some(Instant::now());
        // Unknown at startup preserves the original gates. Never reopen a
        // previously pressured pool on a transient inconsistent read.
        if let Ok(s) = read_slots() { c.1 = pressure(c.1, s.capacity - s.used); }
    }
    c.1 == Pressure::Normal || (player && c.1 == Pressure::PlayersOnly)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reserve_preserves_player_band_and_has_hysteresis() {
        use Pressure::*;
        assert_eq!(pressure(Normal, 71), Normal);
        assert_eq!(pressure(Normal, 40), PlayersOnly);
        assert_eq!(pressure(PlayersOnly, 45), PlayersOnly);
        assert_eq!(pressure(PlayersOnly, 46), Normal);
        assert_eq!(pressure(PlayersOnly, 20), Hold);
        assert_eq!(pressure(Hold, 25), Hold);
        assert_eq!(pressure(Hold, 26), PlayersOnly);
    }
    fn header(used: u32, head: u32) -> [u8; 52] {
        let mut b = [0u8; 52];
        b[0] = 8;
        b[40] = 8;
        for (i, v) in [(8, 1792), (12, 64), (16, used), (32, head), (48, 0x1FFFF)] {
            b[i..i+4].copy_from_slice(&v.to_le_bytes());
        }
        b
    }
    #[test]
    fn every_signature_fits_its_buffer() {
        assert!(SIGNATURES.iter().all(|(_, s)| !s.is_empty() && s.len() <= LONGEST));
    }
    #[test]
    fn counts_come_from_capacity_and_used_not_the_free_head() {
        assert_eq!(slots(&header(4, 19)), Some(Slots { used: 4, capacity: 64 }));
        assert_eq!(slots(&header(64, EMPTY)), Some(Slots { used: 64, capacity: 64 }));
    }
    #[test]
    fn transient_corrupt_and_uninitialized_samples_are_unknown() {
        for (used,head) in [(1, EMPTY),(64,1),(65,1),(63,64)] {
            assert_eq!(slots(&header(used,head)),None);
        }
        for off in [0,9,12,40,48] {
            let mut h = header(0,0); h[off]=0; assert_eq!(slots(&h),None);
        }
    }
}
