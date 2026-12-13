//! Leaves ending another person's ragdoll to the game.
//!
//! The game updates people on its own workers while mods run. When someone
//! goes from limp back to animation, title+0x2D8FFD0 frees that person's
//! ragdoll buffer, with no lock. Some natives do the same at once, on our
//! thread. Both at a time crash the game: in a test our call saw the buffer
//! there, and gone a few instructions later (title+0x2D906F3, 2026-12-13;
//! also 0x276F0B, 0x2766E5, 0x276F17, 0x3BF4, 0x187FB).
//!
//! So while a person is limp, a native that would end it is not called: the
//! gentle `CLEAR_PED_TASKS` takes the place of the immediate one, and a move
//! or a seat is refused, as if the native had not answered. Callers retry.
//! Our own player is left alone: a teleport asked for while limp must work.

use std::sync::{OnceLock, atomic::{AtomicU32, Ordering}};

use larp_mod_api::{Guid, natives as n};

/// The person's index to its ragdoll component: 0, or a pointer.
const COMPONENT: usize = 0x50F_21C0;
/// A person's guid to its entity: 0, or a pointer.
const ENTITY: usize = 0x526_E340;
const COMPONENT_CODE: [u8; 16] = [0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x06, 0x00, 0x75, 0x3A, 0x81, 0xE1];
const ENTITY_CODE: [u8; 16] = [0x56, 0x48, 0x83, 0xEC, 0x20, 0xE8, 0x86, 0x8F, 0x1C, 0xFB, 0x48, 0x85, 0xC0, 0x74, 0x1E, 0x48];
const INDEX: usize = 0x9C;
const STATE: usize = 0x4AC;
/// `STATE`'s low four bits when a person is animated.
const ANIMATED: u32 = 5;

/// How often a call was held back, for the log.
pub(super) static HELD: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Do { Call, Gently, NotNow }

// The host's false answer alone cannot tell a temporary hold from a
// disabled native. Observe one synchronous call, not the global log count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Watch { Idle, Pending(u64, [u64; 2]), Held }

thread_local! {
    static WATCH: std::cell::Cell<Watch> = const { std::cell::Cell::new(Watch::Idle) };
}

fn observed(watch: Watch, hash: u64, guid: [u64; 2], what: Do) -> Watch {
    if watch != Watch::Pending(hash, guid) { return watch; }
    // Consume the match before a host callback can re-enter.
    if what == Do::NotNow { Watch::Held } else { Watch::Idle }
}

pub(super) fn held(hash: u64, ped: Guid, call: impl FnOnce()) -> bool {
    struct Restore(Watch);
    impl Drop for Restore {
        fn drop(&mut self) { WATCH.set(self.0); }
    }
    let _restore = Restore(WATCH.replace(Watch::Pending(hash, [ped.low, ped.high])));
    call();
    WATCH.get() == Watch::Held
}

/// The natives found to reach the free by direct calls. `SET_PED_CAN_RAGDOLL`
/// does too, when it switches the ragdoll off; the mod only switches it on.
fn ends_ragdoll(hash: u64) -> bool {
    matches!(hash, n::CLEAR_PED_TASKS_IMMEDIATELY | n::SET_ENTITY_COORDS | n::SET_ENTITY_COORDS_NO_OFFSET
        | n::_SET_ENTITY_COORDS_AND_HEADING | n::_SET_ENTITY_COORDS_AND_HEADING_NO_OFFSET | n::SET_PED_INTO_VEHICLE)
}

/// The free runs in states 3 to 7, less the animated one. The game sets the
/// state to 2 some calls before it frees the buffer, which this can't see.
/// The buffer itself is no sign: people in state 2 kept one for over 20 s
/// (2026-12-13), and would never be moved again.
fn limp(state: u32) -> bool {
    (3..=7).contains(&(state & 15)) && state & 15 != ANIMATED
}

/// `state` is asked only for a native that matters, `ours` only for a limp person.
fn decide(hash: u64, state: impl FnOnce() -> Option<u32>, ours: impl FnOnce() -> bool) -> Do {
    if !ends_ragdoll(hash) || !state().is_some_and(limp) || ours() { return Do::Call; }
    if hash == n::CLEAR_PED_TASKS_IMMEDIATELY { Do::Gently } else { Do::NotNow }
}

type Entity = unsafe extern "system" fn(*const u64) -> usize;
type Component = unsafe extern "system" fn(u32) -> usize;
static LOOKUPS: OnceLock<Option<(Entity, Component)>> = OnceLock::new();

/// `guid`'s ragdoll state; `None` for a car or an object, or on another build.
/// Call with the native lock held.
fn state(guid: [u64; 2]) -> Option<u32> {
    let (entity, component) = (*LOOKUPS.get_or_init(|| {
        let base = crate::pool::title()?;
        (crate::pool::matches_code(ENTITY, &ENTITY_CODE) && crate::pool::matches_code(COMPONENT, &COMPONENT_CODE))
            // SAFETY: both entries were just matched in the build-checked title.
            .then(|| unsafe { (std::mem::transmute::<usize, Entity>(base + ENTITY), std::mem::transmute::<usize, Component>(base + COMPONENT)) })
    }))?;
    // SAFETY: what IS_PED_RAGDOLL does, under the same lock: guid to entity
    // (checked to be a person), its index to the component, then its state.
    unsafe {
        let item = entity(guid.as_ptr());
        if item == 0 { return None; }
        let at = component(*((item + INDEX) as *const u32));
        (at != 0).then(|| *((at + STATE) as *const u32))
    }
}

// At startup there may not be a player yet. Only a positive match
// exempts a known limp ped; the next call asks again.
fn own_player(guid: [u64; 2], player: Guid) -> bool {
    player.is_some() && [player.low, player.high] == guid
}

// Diagnostic only: coalesce categories until the next mod tick. No extra
// entity reads, no log calls under native locks, no identifiers.
static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
static LEFT: AtomicU32 = AtomicU32::new(36_000);
pub(super) fn init_trace() {
    ENABLED.store(std::env::var("SIXM_LIMP_TRACE").as_deref() == Ok("1"), Ordering::Relaxed);
}

static SEEN: AtomicU32 = AtomicU32::new(0);

fn category(hash: u64) -> u32 {
    match hash {
        n::CLEAR_PED_TASKS_IMMEDIATELY => 1,
        n::SET_PED_INTO_VEHICLE => 2,
        _ => 4, // remaining guarded coordinate setters
    }
}

pub(super) fn flush(m: &larp_mod_api::Mod) {
    if !ENABLED.load(Ordering::Relaxed) || SEEN.load(Ordering::Relaxed) == 0 { return; }
    {
        let Ok(mut last) = LAST.try_lock() else { return; };
        let now = std::time::Instant::now();
        if last.is_some_and(|t| now.duration_since(t).as_millis() < 100) { return; }
        if LEFT.load(Ordering::Relaxed) == 0 { return; }
        if LEFT.fetch_sub(1, Ordering::Relaxed) == 1 { ENABLED.store(false, Ordering::Relaxed); }
        *last = Some(now);
    }
    let bits = SEEN.swap(0, Ordering::Relaxed);
    if bits != 0 {
        m.log(&format!("limp-check: state2={} own_limp={} delete_ped={}",
            bits & 7, (bits >> 3) & 7, bits >> 6));
    }
}

#[cfg(test)]
#[test]
fn diagnostic_masks_keep_observations_separate() {
    let bits = category(n::SET_PED_INTO_VEHICLE) | category(n::SET_ENTITY_COORDS)
        | (category(n::CLEAR_PED_TASKS_IMMEDIATELY) << 3) | 64;
    assert_eq!((bits & 7, (bits >> 3) & 7, bits >> 6), (6, 1, 1));
}

/// What to do with a native call on the entity in its first two slots.
/// `player` asks the game who our own person is.
pub(super) fn check(hash: u64, args: &[u64], player: impl FnOnce() -> Guid) -> Do {
    if hash == n::DELETE_PED && ENABLED.load(Ordering::Relaxed) { SEEN.fetch_or(64, Ordering::Relaxed); }
    if !ends_ragdoll(hash) || args.len() < 2 { return Do::Call; }
    let guid = [args[0], args[1]];
    let sample = crate::pool::with_native_lock(|_| state(guid)).flatten();
    let what = decide(hash, || sample, || own_player(guid, player()));
    if ENABLED.load(Ordering::Relaxed) {
        if sample.is_some_and(|s| s & 15 == 2) {
            SEEN.fetch_or(category(hash), Ordering::Relaxed);
        } else if what == Do::Call && sample.is_some_and(limp) {
            SEEN.fetch_or(category(hash) << 3, Ordering::Relaxed);
        }
    }
    WATCH.set(observed(WATCH.get(), hash, guid, what));
    if what != Do::Call { HELD.fetch_add(1, Ordering::Relaxed); }
    what
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_calls_that_end_a_ragdoll_of_someone_limp_are_held_back() {
        for s in [3, 4, 6, 7, 0x30 | 6] {
            assert_eq!(decide(n::CLEAR_PED_TASKS_IMMEDIATELY, || Some(s), || false), Do::Gently);
            assert_eq!(decide(n::SET_ENTITY_COORDS, || Some(s), || false), Do::NotNow);
            assert_eq!(decide(n::SET_PED_INTO_VEHICLE, || Some(s), || false), Do::NotNow);
            assert_eq!(decide(n::SET_ENTITY_COORDS, || Some(s), || true), Do::Call, "our own player");
        }
        for s in [0, 1, 2, ANIMATED, 8, 0x10 | ANIMATED] {
            assert_eq!(decide(n::CLEAR_PED_TASKS_IMMEDIATELY, || Some(s), || false), Do::Call);
        }
        assert_eq!(decide(n::SET_ENTITY_COORDS, || None, || false), Do::Call, "a car, or another build");
    }

    #[test]
    fn only_a_known_matching_player_can_move_while_limp() {
        let player = Guid { low: 7, high: 9 };
        let action = |ped, me| decide(n::SET_ENTITY_COORDS, || Some(6), || own_player(ped, me));
        assert_eq!(action([7, 9], Guid::NONE), Do::NotNow);
        assert_eq!(action([0, 0], Guid::NONE), Do::NotNow);
        assert_eq!(action([7, 8], player), Do::NotNow);
        assert_eq!(action([6, 9], player), Do::NotNow);
        assert_eq!(action([7, 9], player), Do::Call);
    }

    #[test]
    fn only_a_matching_hold_defers_boarding_not_a_disabled_host_native() {
        let seat = n::SET_PED_INTO_VEHICLE;
        let ped = [7, 9];
        let pending = Watch::Pending(seat, ped);
        assert_eq!(observed(pending, n::SET_ENTITY_COORDS, ped, Do::NotNow), pending);
        assert_eq!(observed(pending, seat, [7, 8], Do::NotNow), pending);
        assert_eq!(observed(pending, seat, ped, Do::NotNow), Watch::Held);
        let sent = observed(pending, seat, ped, Do::Call);
        assert_eq!(sent, Watch::Idle); // even if the host then returns false
        assert_eq!(observed(sent, seat, ped, Do::NotNow), Watch::Idle);
    }

    #[test]
    fn other_natives_cost_no_lookup() {
        assert_eq!(decide(n::SET_ENTITY_HEALTH, || unreachable!(), || unreachable!()), Do::Call);
        assert_eq!(check(n::SET_ENTITY_COORDS, &[1], || unreachable!()), Do::Call);
    }
}
