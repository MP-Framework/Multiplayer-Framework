//! Passive, bounded samples of two of the title's fixed pools, and whether
//! they have room for one more copy. Never call a title function or walk a
//! free list while another thread may be changing it.
//!
//! - Drawables: 200, one or more to each car and person.
//! - Movements: 600, taken by people while they act. Measured 2026-12-13:
//!   20 to 40 in use with the player alone, hardly one to each of 18 other
//!   players, but 4 to 5 to each copy of a pedestrian, which is always given
//!   something to do. A player who joined 17 others was given 78 such copies
//!   in 18 seconds, about 7 places each; the pool ran empty and the title
//!   stopped (an assert at title+F20D57, then title+11E4B97).
//!
//! Copies of traffic wait while either is short, so that other players
//! always find room.

struct Pool {
    /// Where the title keeps the pool's address.
    global: usize,
    /// Code that uses it: any other layout is rejected.
    signatures: &'static [(usize, &'static [u8])],
    size: u32,
    /// The free list's end, and the mark of a place in use.
    empty: u32,
    mask: u32,
    /// With no more free than this nothing is made (and again from the
    /// second number on), or only players are.
    hold: (u32, u32),
    players_only: (u32, u32),
}

static DRAWABLES: Pool = Pool {
    global: 0x8FE_0848,
    signatures: &[
        (0x142_6FEC, &[0x48, 0x8B, 0x0D, 0x55, 0x98, 0xBB, 0x07]),
        (0x142_7030, &[0xF0, 0xFF, 0x41, 0x10]),
        (0x16C_BEC1, &[0x48, 0x89, 0x06, 0x89, 0x5E, 0x08, 0x89, 0x7E, 0x0C]),
        (0x590_59A1, &[0x41, 0xB8, 0x00, 0x07, 0x00, 0x00]),
    ],
    size: 1792,
    empty: 0x1FFFE,
    mask: 0x1FFFF,
    // Counts are drawable records, not an assumed number of cars. Keep an
    // extra band for arrivals and hysteresis for ordinary traffic churn.
    hold: (20, 26),
    players_only: (40, 46),
};

static MOVEMENTS: Pool = Pool {
    global: 0xA9E_8AD0,
    signatures: &[
        // The place taken (and the stop when there is none), and the one
        // user that looks first: capacity at +0Ch, used at +10h.
        (0xF2_0CB4, &[0x48, 0x8B, 0x0D, 0x15, 0x7E, 0xAC, 0x09]),
        (0xF2_0CC9, &[0x3D, 0xFE, 0xFF, 0xFF, 0x00, 0x0F, 0x84]),
        (0x34F_051B, &[0x48, 0x8B, 0x0D, 0xAE, 0x85, 0x4F, 0x07, 0x8B, 0x41, 0x0C, 0x3B, 0x41, 0x10]),
    ],
    size: 1536,
    empty: 0xFF_FFFE,
    mask: 0xFF_FFFF,
    // Some 60 copies walking calmly reach this; the rest is for players and
    // for those 60 at their busiest (7 each).
    hold: (60, 90),
    players_only: (280, 320),
};

const LONGEST: usize = 16;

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

fn slots(pool: &Pool, buf: &[u8; 52]) -> Option<Slots> {
    let word = |at: usize| u32::from_le_bytes(buf[at..at + 4].try_into().unwrap());
    let present = |at: usize| buf[at..at + 8].iter().any(|&b| b != 0);
    let (capacity, used, head) = (word(12), word(16), word(32));
    // Allocation and release adjust head and used separately. Don't report
    // inconsistent observations, uninitialized pools or impossible counts.
    if !present(0) || !present(40) || word(8) != pool.size || word(48) != pool.mask
        || capacity == 0 || capacity > pool.empty || used > capacity
        || (head != pool.empty && head >= capacity) || (head == pool.empty) != (used == capacity)
    { return None; }
    Some(Slots { used, capacity })
}

/// The pool's numbers as an event line, or why they can't be read.
fn read_slots(pool: &Pool) -> Result<Slots, String> {
    // SAFETY: the exact image name is NUL-terminated. No title code is run.
    let base = unsafe { super::GetModuleHandleA(super::IMAGE.as_ptr()) };
    if base == 0 { return Err("the title's image isn't loaded".into()); }
    for &(rva, expected) in pool.signatures {
        let mut bytes = [0u8; LONGEST];
        let dst = &mut bytes[..expected.len()];
        if !read(base + rva, dst) { return Err(format!("title+{rva:x} can't be read")); }
        if dst != expected { return Err(format!("title+{rva:x} is {dst:02x?}, not {expected:02x?}")); }
    }
    let global = base + pool.global;
    let p = pointer(global).filter(|&p| p != 0).ok_or("no pool yet")?;
    let mut buf = [0; 52];
    if !read(p, &mut buf) || pointer(global) != Some(p) { return Err("the pool moved".into()); }
    let s = slots(pool, &buf).ok_or_else(|| format!("the pool's header doesn't add up: {buf:02x?}"))?;
    Ok(s)
}

pub(super) fn sample() -> Result<String, String> {
    let s = read_slots(&DRAWABLES)?;
    // The allocation site chooses its heap through thread-local state.
    // System RAM, process working set and this pool are not that heap.
    Ok(format!("ev=drawable_health used={} capacity={} slots_left={} heap_known=0",
        s.used, s.capacity, s.capacity - s.used))
}

/// How full the movements are.
pub(super) fn movement_sample() -> Result<String, String> {
    let s = read_slots(&MOVEMENTS)?;
    let state = match look(&MOVEMENTS, &MOVEMENT_STATE) {
        Pressure::Normal => "open",
        Pressure::PlayersOnly => "players_only",
        Pressure::Hold => "hold",
    };
    Ok(format!("ev=movement_pool used={} capacity={} slots_left={} copies={state}", s.used, s.capacity, s.capacity - s.used))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pressure { Normal, PlayersOnly, Hold }

fn pressure(pool: &Pool, last: Pressure, free: u32) -> Pressure {
    if free <= pool.hold.0 || (last == Pressure::Hold && free < pool.hold.1) { Pressure::Hold }
    else if free <= pool.players_only.0 || (last != Pressure::Normal && free < pool.players_only.1) { Pressure::PlayersOnly }
    else { Pressure::Normal }
}

type Cached = std::sync::Mutex<(Option<std::time::Instant>, Pressure)>;
static MOVEMENT_STATE: Cached = Cached::new((None, Pressure::Normal));
static DRAWABLE_STATE: Cached = Cached::new((None, Pressure::Normal));

/// How short a pool is, looked at again when the last look is old.
fn look(pool: &Pool, cache: &Cached) -> Pressure {
    use std::time::{Duration, Instant};
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if c.0.is_none_or(|t| t.elapsed() >= Duration::from_millis(100)) {
        c.0 = Some(Instant::now());
        // Unknown at startup preserves the original gates. Never reopen a
        // previously pressured pool on a transient inconsistent read.
        if let Ok(s) = read_slots(pool) { c.1 = pressure(pool, c.1, s.capacity - s.used); }
    }
    c.1
}

fn room(pool: &Pool, cache: &Cached, player: bool) -> bool {
    let now = look(pool, cache);
    now == Pressure::Normal || (player && now == Pressure::PlayersOnly)
}

/// Whether copies of traffic people have to wait for movements. The game's
/// own people take them too, so those are held off meanwhile where another
/// player's are shown, and copies far away give theirs back.
pub(super) fn people_short() -> bool {
    look(&MOVEMENTS, &MOVEMENT_STATE) != Pressure::Normal || look(&DRAWABLES, &DRAWABLE_STATE) != Pressure::Normal
}

/// Whether the drawables are so short that not even a player gets a body.
/// Then far traffic gives its places back too, cars and all, and the game
/// makes none of its own: otherwise the players wait for good, as nothing
/// else frees a place.
pub(super) fn players_blocked() -> bool {
    look(&DRAWABLES, &DRAWABLE_STATE) == Pressure::Hold
}

/// Whether there is room for one more copy of a car.
pub(super) fn admits(player: bool) -> bool {
    room(&DRAWABLES, &DRAWABLE_STATE, player)
}

/// Whether there is room for one more copy of a person.
pub(super) fn admits_person(player: bool) -> bool {
    admits(player) && room(&MOVEMENTS, &MOVEMENT_STATE, player)
}

/// Players who get no body because a pool is short: told once when it has
/// lasted, and once when it is over. Until now nobody could see it.
#[derive(Default)]
struct Waiting { since: Option<std::time::Instant>, last: Option<std::time::Instant>, told: bool }

impl Waiting {
    const TELL_AFTER: std::time::Duration = std::time::Duration::from_secs(3);
    /// Asked again every frame while it lasts.
    const OVER_AFTER: std::time::Duration = std::time::Duration::from_secs(2);

    fn refused(&mut self, now: std::time::Instant) {
        self.since.get_or_insert(now);
        self.last = Some(now);
    }

    /// `Some(None)`: it has begun. `Some(Some(how long))`: it is over.
    fn change(&mut self, now: std::time::Instant) -> Option<Option<std::time::Duration>> {
        let (since, last) = (self.since?, self.last?);
        if now.saturating_duration_since(last) >= Self::OVER_AFTER {
            let told = self.told;
            *self = Self::default();
            return told.then(|| Some(last.saturating_duration_since(since)));
        }
        if !self.told && last.saturating_duration_since(since) >= Self::TELL_AFTER {
            self.told = true;
            return Some(None);
        }
        None
    }
}

static WAITING: std::sync::Mutex<Waiting> = std::sync::Mutex::new(Waiting { since: None, last: None, told: false });

/// A player was due a body and there was no room for one.
pub(super) fn player_refused() {
    WAITING.lock().unwrap_or_else(|e| e.into_inner()).refused(std::time::Instant::now());
}

/// What to tell about players waiting for room, when that has changed.
pub(super) fn waiting_report() -> Option<String> {
    let change = WAITING.lock().unwrap_or_else(|e| e.into_inner()).change(std::time::Instant::now())?;
    let state = change.map_or_else(|| "begin".to_string(), |d| format!("end secs={}", d.as_secs()));
    Some(format!("ev=player_no_room phase={state} {}", people_free()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reserve_preserves_player_band_and_has_hysteresis() {
        use Pressure::*;
        let pressure = |last, free| pressure(&DRAWABLES, last, free);
        assert_eq!(pressure(Normal, 71), Normal);
        assert_eq!(pressure(Normal, 40), PlayersOnly);
        assert_eq!(pressure(PlayersOnly, 45), PlayersOnly);
        assert_eq!(pressure(PlayersOnly, 46), Normal);
        assert_eq!(pressure(PlayersOnly, 20), Hold);
        assert_eq!(pressure(Hold, 25), Hold);
        assert_eq!(pressure(Hold, 26), PlayersOnly);
    }
    #[test]
    fn traffic_waits_long_before_players_do() {
        use Pressure::*;
        let pressure = |last, free| pressure(&MOVEMENTS, last, free);
        assert_eq!([579, 281].map(|free| pressure(Normal, free)), [Normal; 2]);
        assert_eq!([280, 61].map(|free| pressure(Normal, free)), [PlayersOnly; 2]);
        assert_eq!([60, 0].map(|free| pressure(Normal, free)), [Hold; 2]);
        assert_eq!([319, 320].map(|free| pressure(PlayersOnly, free)), [PlayersOnly, Normal]);
        assert_eq!([89, 90].map(|free| pressure(Hold, free)), [Hold, PlayersOnly]);
    }
    #[test]
    fn players_without_room_are_told_about_once_each_way() {
        use std::time::{Duration, Instant};
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut w = Waiting::default();
        assert_eq!(w.change(t), None);
        // A short squeeze is nothing to tell about.
        w.refused(at(0));
        w.refused(at(1000));
        assert_eq!(w.change(at(1000)), None);
        assert_eq!(w.change(at(3000)), None);
        // A long one is: once when it lasts, once when it is over.
        for ms in (4000..=9000).step_by(100) {
            w.refused(at(ms));
            assert_eq!(w.change(at(ms)), (ms == 7000).then_some(None));
        }
        assert_eq!(w.change(at(10_900)), None);
        assert_eq!(w.change(at(11_000)), Some(Some(Duration::from_secs(5))));
        assert_eq!(w.change(at(12_000)), None);
    }
    #[test]
    fn the_movement_pool_is_read_as_the_title_lays_it_out() {
        // As read in the running game, the player alone (2026-12-13).
        let mut b = [0u8; 52];
        b[0] = 8;
        b[40] = 8;
        for (i, v) in [(8, 1536u32), (12, 600), (16, 21), (32, 0x23), (48, 0xFF_FFFF)] {
            b[i..i + 4].copy_from_slice(&v.to_le_bytes());
        }
        assert_eq!(slots(&MOVEMENTS, &b), Some(Slots { used: 21, capacity: 600 }));
        assert_eq!(slots(&DRAWABLES, &b), None);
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
        for pool in [&DRAWABLES, &MOVEMENTS] {
            assert!(pool.signatures.iter().all(|(_, s)| !s.is_empty() && s.len() <= LONGEST));
        }
    }
    #[test]
    fn counts_come_from_capacity_and_used_not_the_free_head() {
        const EMPTY: u32 = 0x1FFFE;
        let slots = |b: &[u8; 52]| slots(&DRAWABLES, b);
        assert_eq!(slots(&header(4, 19)), Some(Slots { used: 4, capacity: 64 }));
        assert_eq!(slots(&header(64, EMPTY)), Some(Slots { used: 64, capacity: 64 }));
    }
    #[test]
    fn transient_corrupt_and_uninitialized_samples_are_unknown() {
        const EMPTY: u32 = 0x1FFFE;
        let slots = |b: &[u8; 52]| slots(&DRAWABLES, b);
        for (used,head) in [(1, EMPTY),(64,1),(65,1),(63,64)] {
            assert_eq!(slots(&header(used,head)),None);
        }
        for off in [0,9,12,40,48] {
            let mut h = header(0,0); h[off]=0; assert_eq!(slots(&h),None);
        }
    }
}

pub(super) fn people_free() -> String {
    let free = |pool| read_slots(pool).map_or_else(|_| "na".to_string(), |s| (s.capacity-s.used).to_string());
    format!("movement_free={} drawable_free={}", free(&MOVEMENTS), free(&DRAWABLES))
}
