//! Direct read/write of a Road or Bike vehicle's control-input component
//! (`steering`, `throttle`, `brake`, `handbrake`).
//!
//! Portions ported from GotTwoApples (https://github.com/TideOPL/GotTwoApples),
//! crates/gottwoapples-game/src/vehicle/{read,apply}.rs & docs/research/carinput/NOTES.md,
//! by TideOPL, GPL-3.0-or-later.
//!
//! ## Title offsets and confidence (1.0.2.1 build only)
//!
//! Every RVA below is gated by [`crate::pool::title`] and a 16-byte entry-code
//! check via [`crate::pool::matches_code`] against the 1.0.2.1 title image. On
//! any other build [`available`] returns `false` and SixM falls back cleanly to
//! its legacy `SET_VEHICLE_STEER_BIAS` / `SET_VEHICLE_HANDBRAKE` path.
//!
//! - **High confidence** (statically verified on 1.0.2.1 and live-tested in
//!   GotTwoApples): control component lookup (`0x04EC2D10`, slot `0x0C`),
//!   getters (`0x054943E0`, `0x04EC2D60`, `0x04EC2F00`, `0x04FCF9D0`),
//!   generic fetch (`0x04EC2DA0`), key-def lookup (`0x04EC2F60`), per-frame
//!   setter `veh_ci_store` (`0x01631990`) with 16-byte-aligned [`CiValue`] and
//!   `CI_FORCED` (`0x20000`, beats AI/player/modifier/script writers), and
//!   key-enable helper `veh_set_ci_enabled_h` (`0x03826C90`).
//! - **Per-frame lifetime & neutral release:** writes live one frame until the
//!   component resolves; a clean component does not resolve, so stopping needs
//!   one neutral write on release.
//! - **Strict Road/Bike gate:** both the caller's model check and the live
//!   entity's `CVehicleModelInfo+0x1DC` (`veh_type`) + `CVehicle+0xFA`
//!   (`class_byte <= 6`) must classify as [`VehicleClass::Road`] or
//!   [`VehicleClass::Bike`]. Aircraft, boats, bicycles, trains and unreadable
//!   entities never receive `carinput` writes or the 60-frame enable fallback.
//! - **Medium confidence (check in game on SixM copies):** physics response on
//!   a copy whose engine/driver state is managed by SixM's `steer_vehicle` loop
//!   (confirmed live in GotTwoApples; verify wheels, steering wheel, revs,
//!   brake/reverse lights, bike lean, and release behavior in SixM).
//! - **Low confidence (check in game):** the `burnout` key (`0x6C30709D`,
//!   named in `carinput/NOTES.md` §2, not used by GotTwoApples). The driver's
//!   car reads it with the other four; a copy whose driver is doing a burnout
//!   gets it written too, in the type its key definition has, so its driven
//!   wheels spin on the spot instead of the brake holding them.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use larp_mod_api::{Args, Guid, Mod, natives as n};
use larp_net::DriverInputs;

use crate::pool;

// ---- Verified 1.0.2.1 title RVAs & 16-byte entry prologues ----

/// `resolve_guid(&GuidWords) -> CEntity*` (same resolver used by `paint_factory.rs`).
const RESOLVE_GUID: (usize, [u8; 16]) = (
    0x00D3_5050,
    [
        0x56, 0x48, 0x83, 0xEC, 0x20, 0xE8, 0x76, 0x22, 0x70, 0xFF, 0x48, 0x85, 0xC0, 0x74, 0x1E,
        0x48,
    ],
);
/// `veh_steer_comp(u32 vehicle_entity_id) -> Comp*` (ECS slot `0x0C`).
const VEH_STEER_COMP: (usize, [u8; 16]) = (
    0x04EC_2D10,
    [
        0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00, 0x04, 0x00, 0x75, 0x3A, 0x81,
        0xE1,
    ],
);
/// `veh_get_steering_from_comp(Comp*) -> f32` (-1..1, fraction of full lock).
const VEH_GET_STEERING: (usize, [u8; 16]) = (
    0x0549_43E0,
    [
        0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x89, 0xCF, 0x8B, 0x49, 0x1C, 0x48, 0xBE,
        0x00,
    ],
);
/// `veh_get_throttle_from_comp(Comp*) -> f32`.
const VEH_GET_THROTTLE: (usize, [u8; 16]) = (
    0x04EC_2D60,
    [
        0x48, 0x83, 0xEC, 0x28, 0x48, 0x8D, 0x54, 0x24, 0x20, 0x49, 0xB8, 0x00, 0x00, 0x00, 0x00,
        0xDC,
    ],
);
/// `veh_get_brake_from_comp(Comp*) -> f32`.
const VEH_GET_BRAKE: (usize, [u8; 16]) = (
    0x04EC_2F00,
    [
        0x48, 0x83, 0xEC, 0x28, 0x48, 0x8D, 0x54, 0x24, 0x20, 0x49, 0xB8, 0x00, 0x00, 0x00, 0x00,
        0x3C,
    ],
);
/// `veh_get_handbrake_from_comp(Comp*) -> u8` (bool: value > 0).
const VEH_GET_HANDBRAKE: (usize, [u8; 16]) = (
    0x04FC_F9D0,
    [
        0x56, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x8D, 0x74, 0x24, 0x28, 0x49, 0xB8, 0x00, 0x00, 0x00,
        0x00,
    ],
);
/// `veh_ci_store(u32 vehicle_id, u64 key64, const CiValue* /*16-aligned*/, u32 flags)`.
const VEH_CI_STORE: (usize, [u8; 16]) = (
    0x0163_1990,
    [
        0x56, 0x57, 0x48, 0x83, 0xEC, 0x58, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x40, 0xC4, 0xC1, 0x78,
        0x28,
    ],
);
/// `veh_ci_fetch(Comp*, CiValue* out8, u64 key64) -> CiValue*`.
const VEH_CI_FETCH: (usize, [u8; 16]) = (
    0x04EC_2DA0,
    [
        0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xD6, 0x4C, 0x89, 0xC2,
        0x4C,
    ],
);
/// `veh_ci_def_of(Comp*, u64 key64) -> KeyDef*` (`+8` min f32, `+0xC` max f32).
const VEH_CI_DEF_OF: (usize, [u8; 16]) = (
    0x04EC_2F60,
    [
        0x41, 0x56, 0x56, 0x57, 0x53, 0x8B, 0x41, 0x28, 0x49, 0x89, 0xD0, 0x49, 0xC1, 0xE8, 0x20,
        0x85,
    ],
);
/// `veh_set_ci_enabled_h(const GuidWords*, u64 hash, u8 enabled)` (Road/Bike ONLY).
const VEH_SET_CI_ENABLED_H: (usize, [u8; 16]) = (
    0x0382_6C90,
    [
        0x56, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x48, 0x8B, 0x01, 0x48, 0x8B, 0x49, 0x08, 0x48, 0x89,
        0x44,
    ],
);

// ---- Struct offsets (verified on 1.0.2.1) ----

const OFF_ENTITY_MODEL_INFO: usize = 0x20;
const OFF_ENTITY_TYPE: usize = 0x30;
const ENTITY_TYPE_VEHICLE: u8 = 2;
const OFF_ENTITY_ID: usize = 0x9C;
const VEH_ID_KIND_MASK: u32 = 0x003E_0000;
const VEH_ID_KIND_VEHICLE: u32 = 0x0004_0000;
const OFF_VEH_CLASS_BYTE: usize = 0xFA;
const OFF_MODEL_INFO_VEH_TYPE: usize = 0x1DC;
const OFF_CI_VALUES_COUNT: usize = 0x1C;
const OFF_CI_VALUES_PTR: usize = 0x20;

// ---- Control-input constants ----

/// Forced write priority flag: wins over AI, player, modifier and script writers.
pub const CI_FORCED: u32 = 0x2_0000;
/// Road control-input JOAAT keys (`carinput/NOTES.md` §2).
pub const CI_KEY_STEERING: u32 = 0x74D5_E091;
pub const CI_KEY_THROTTLE: u32 = 0xEA01_51DC;
pub const CI_KEY_BRAKE: u32 = 0x0E83_633C;
pub const CI_KEY_HANDBRAKE: u32 = 0x281E_61A5;
/// `burnout` (`carinput/NOTES.md` §2): written only while the driver does one.
pub const CI_KEY_BURNOUT: u32 = 0x6C30_709D;

pub const ROAD_CI_KEYS: [u32; 4] = [
    CI_KEY_STEERING,
    CI_KEY_THROTTLE,
    CI_KEY_BRAKE,
    CI_KEY_HANDBRAKE,
];

/// Read-back tolerance for `carinput` write confirmation (`carinput/NOTES.md` §11.3).
pub const CI_READBACK_TOLERANCE: f32 = 0.01;
/// Consecutive real misses before running `veh_set_ci_enabled_h`.
pub const CI_ENABLE_FALLBACK_FRAMES: u32 = 60;
/// Consecutive real misses after enabling before falling back to legacy controls.
pub const CI_RECOVERY_FAIL_FRAMES: u32 = 15;
/// Readbacks that came back with nothing (`veh_ci_fetch` returning `None`) are
/// counted in `unavailable_reads` but never turn the inputs off: they say
/// nothing about whether the write took. On remote copies in the game every
/// readback came back empty while the written inputs turned the wheels.
/// Maximum total neutral-release attempts (initial attempt + queued game-thread retries).
pub const CI_RELEASE_MAX_ATTEMPTS: u32 = 30;
/// Maximum wall-clock window for queued neutral-release retries.
pub const CI_RELEASE_RETRY_WINDOW: Duration = Duration::from_secs(2);

/// Encodes a 32-bit JOAAT key into the 64-bit `hash << 32` format expected by
/// `veh_ci_store`, `veh_ci_fetch`, and `veh_ci_def_of`.
#[inline]
pub const fn ci_key64(hash: u32) -> u64 {
    (hash as u64) << 32
}

/// 16-byte-aligned control-input value (`{f32, u32 type}`, `type 0 = float`),
/// required because `veh_ci_store` (`0x01631990`) loads it with `vmovaps`.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CiValue {
    pub v: f32,
    pub ty: u32,
    pub _pad: [u32; 2],
}

impl CiValue {
    #[inline]
    pub const fn float(v: f32) -> Self {
        Self {
            v,
            ty: 0,
            _pad: [0; 2],
        }
    }
}

#[repr(C, align(16))]
struct GuidWords([u64; 2]);

/// High-level vehicle locomotion class with safe default [`VehicleClass::Other`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum VehicleClass {
    /// Motorized 4-wheeled road/offroad vehicles (`Car = 0`, `Quad = 2`, class byte `<= 6`).
    Road,
    /// Motorized motorcycles (`Bike = 7`, class byte `<= 6`).
    Bike,
    /// Watercraft (`Boat/Jetski = 9`, `Canoe = 10`, `RowingBoat = 11`).
    Boat,
    /// Helicopters (`Heli = 5`).
    Heli,
    /// Fixed-wing aircraft & airships (`Plane = 1`, `Blimp = 6`).
    Plane,
    /// Bicycles (`8`), trains (`12..=14`), draft/mounted (`3..=4`), or unreadable/unknown.
    #[default]
    Other,
}

impl VehicleClass {
    /// True ONLY for motorized wheeled road vehicles (`Road` or `Bike`).
    #[inline]
    pub const fn is_road_or_bike(self) -> bool {
        matches!(self, Self::Road | Self::Bike)
    }
}

/// Pure classification table mapping `(CVehicleModelInfo + 0x1DC veh_type,
/// CVehicle + 0xFA class_byte)` into [`VehicleClass`].
pub const fn classify_raw(veh_type: Option<u8>, class_byte: Option<u8>) -> VehicleClass {
    let class_is_road = matches!(class_byte, Some(0..=6));
    match veh_type {
        Some(0 | 2) => {
            if class_is_road {
                VehicleClass::Road
            } else {
                VehicleClass::Other
            }
        }
        Some(7) => {
            if class_is_road {
                VehicleClass::Bike
            } else {
                VehicleClass::Other
            }
        }
        Some(1 | 6) => VehicleClass::Plane,
        Some(5) => VehicleClass::Heli,
        Some(9..=11) => VehicleClass::Boat,
        _ => VehicleClass::Other,
    }
}

/// Per-copy road `carinput` tracking state (never active on aircraft/boats).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CarInputState {
    pub active: bool,
    pub engine_primed: bool,
    pub defs_probed: bool,
    pub enable_tried: bool,
    pub fallback: bool,
    pub ranges: [Option<(f32, f32)>; 4],
    pub last_written: Option<[f32; 4]>,
    pub checked_frames: u32,
    pub won_frames: u32,
    pub consecutive_misses: u32,
    pub unavailable_reads: u32,
    /// The `burnout` key's definition was looked for.
    pub burnout_probed: bool,
    /// The `burnout` key's value type (0 float, 1 int), when the car has one.
    pub burnout_ty: Option<u32>,
    /// The `burnout` key read as switched off on this car (enabled once on use).
    pub burnout_disabled: bool,
}

#[inline]
fn is_neutral(vals: [f32; 4]) -> bool {
    vals.iter().all(|v| v.abs() <= CI_READBACK_TOLERANCE)
}

impl CarInputState {
    /// Checks last frame's write against `got` readback (each key clamped to its
    /// `KeyDef` range) and updates consecutive real-miss and unavailable-read
    /// counters.
    ///
    /// Frames where both the clamped write and the readback are neutral are
    /// ignored so idle `0` readbacks cannot mask a broken writer or switch off
    /// the 60-frame enable recovery.
    pub fn record_readback(&mut self, got: Option<[f32; 4]>) {
        let Some(want) = self.last_written else {
            return;
        };
        let Some(got) = got else {
            self.unavailable_reads = self.unavailable_reads.saturating_add(1);
            return;
        };
        self.unavailable_reads = 0;

        let mut expected = [0.0f32; 4];
        for i in 0..4 {
            expected[i] = self.ranges[i].map_or(want[i], |(lo, hi)| {
                if lo <= hi { want[i].clamp(lo, hi) } else { want[i] }
            });
        }

        if is_neutral(expected) && is_neutral(got) {
            return;
        }

        self.checked_frames = self.checked_frames.saturating_add(1);
        let matched = expected
            .iter()
            .zip(got.iter())
            .all(|(&e, &g)| (e - g).abs() <= CI_READBACK_TOLERANCE);
        if matched {
            self.won_frames = self.won_frames.saturating_add(1);
            self.consecutive_misses = 0;
        } else {
            self.consecutive_misses = self.consecutive_misses.saturating_add(1);
        }
    }
}

/// Pure gate deciding whether the 60-frame readback / `veh_set_ci_enabled_h`
/// recovery may run. **Never** returns `true` for aircraft, boats, or `Other`.
#[inline]
pub const fn should_run_ci_readback_enable(
    live_class: VehicleClass,
    consecutive_misses: u32,
    enable_tried: bool,
) -> bool {
    live_class.is_road_or_bike()
        && !enable_tried
        && consecutive_misses >= CI_ENABLE_FALLBACK_FRAMES
}

/// Pure gate deciding whether `carinput` recovery has failed and `apply` must
/// return `false` so `drive::apply_controls` falls back to legacy controls:
/// only real misses (a readback that differs) after the enable recovery, never
/// readbacks that could not be read.
#[inline]
pub const fn should_fallback_to_legacy(consecutive_misses: u32, enable_tried: bool) -> bool {
    enable_tried && consecutive_misses >= CI_RECOVERY_FAIL_FRAMES
}

fn sanitize(v: f32, lo: f32, hi: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { 0.0 }
}

fn clamp_inputs(inputs: DriverInputs) -> [f32; 4] {
    [
        sanitize(inputs.steer, -1.0, 1.0),
        sanitize(inputs.throttle, -1.0, 1.0),
        sanitize(inputs.brake, 0.0, 1.0),
        if inputs.handbrake { 1.0 } else { 0.0 },
    ]
}

/// Whether all required 1.0.2.1 entry bytes match the loaded title image.
pub fn available() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        [
            RESOLVE_GUID,
            VEH_STEER_COMP,
            VEH_GET_STEERING,
            VEH_GET_THROTTLE,
            VEH_GET_BRAKE,
            VEH_GET_HANDBRAKE,
            VEH_CI_STORE,
            VEH_CI_FETCH,
            VEH_CI_DEF_OF,
            VEH_SET_CI_ENABLED_H,
        ]
        .iter()
        .all(|(rva, bytes)| pool::matches_code(*rva, bytes) || guarded(*rva, bytes))
    })
}

/// The first instructions of sixm's own null guard (`native_guards::nothing`):
/// `test rcx,rcx; jne +3; xor eax,eax; ret`, then the function's own head.
const NULL_GUARD: [u8; 8] = [0x48, 0x85, 0xC9, 0x75, 3, 0x31, 0xC0, 0xC3];

/// Whether `rva` holds a jump to sixm's null guard over this same function
/// (crashfix's "vehicle controls" guards `veh_ci_def_of` since build 182).
/// The guard runs the original code for any non-null first argument, so the
/// entry is still the one these calls expect; only its bytes moved.
fn guarded(rva: usize, bytes: &[u8; 16]) -> bool {
    let Some(at) = pool::title().and_then(|base| base.checked_add(rva)) else { return false };
    if !pool::readable(at, 14) {
        return false;
    }
    // SAFETY: 14 readable bytes of the title's code, checked above.
    let jump: [u8; 14] = unsafe { std::ptr::read_unaligned(at as *const [u8; 14]) };
    let Some(stub) = guard_stub(&jump) else { return false };
    if !pool::readable(stub, NULL_GUARD.len() + GUARDED_HEAD) {
        return false;
    }
    // SAFETY: the stub's bytes are readable, checked above.
    let code = unsafe { std::slice::from_raw_parts(stub as *const u8, NULL_GUARD.len() + GUARDED_HEAD) };
    wraps(code, bytes)
}

/// How many of the function's first bytes the guard copies (whole instructions).
const GUARDED_HEAD: usize = 15;

/// The stub an absolute `jmp [rip+0]; dq stub` at a function's entry goes to.
fn guard_stub(jump: &[u8; 14]) -> Option<usize> {
    (jump[..6] == [0xFF, 0x25, 0, 0, 0, 0]).then(|| u64::from_le_bytes(jump[6..].try_into().expect("8 bytes")) as usize)
}

/// Whether `code` is the null guard followed by the function's own head.
fn wraps(code: &[u8], bytes: &[u8; 16]) -> bool {
    code.len() >= NULL_GUARD.len() + GUARDED_HEAD
        && code[..NULL_GUARD.len()] == NULL_GUARD
        && code[NULL_GUARD.len()..NULL_GUARD.len() + GUARDED_HEAD] == bytes[..GUARDED_HEAD]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingRelease {
    leave_parked: bool,
    remove: bool,
    attempts: u32,
    started_at: Instant,
}

#[derive(Default)]
struct Store {
    states: HashMap<Guid, CarInputState>,
    pending_releases: HashMap<Guid, PendingRelease>,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

enum CompLookup {
    /// Live Road/Bike vehicle with a readable control-input component.
    Ready(VehicleClass, u32, usize),
    /// Handle is confirmed absent (null lookup, non-vehicle, or non-Road/Bike).
    Gone,
    /// Transient lookup failure (unreadable entity/model_info or unresolved component).
    Unavailable,
}

/// Resolves a vehicle `Guid` under the native lock and verifies it is a live
/// Road or Bike `CVehicle` with a valid control-input component.
///
/// # Safety
/// Caller must hold the title's native lock (`pool::with_native_lock`) and have
/// verified [`available()`].
unsafe fn resolve_road_comp(base: usize, veh: Guid) -> CompLookup {
    let words = GuidWords([veh.low, veh.high]);
    let resolve: extern "system" fn(*const GuidWords) -> usize =
        unsafe { std::mem::transmute(base + RESOLVE_GUID.0) };
    let entity = resolve(&words);
    if entity == 0 {
        return CompLookup::Gone;
    }
    if !pool::readable(entity, 0x100) {
        return CompLookup::Unavailable;
    }
    if unsafe { *((entity + OFF_ENTITY_TYPE) as *const u8) } != ENTITY_TYPE_VEHICLE {
        return CompLookup::Gone;
    }
    let model_info = unsafe { *((entity + OFF_ENTITY_MODEL_INFO) as *const usize) };
    if !pool::readable(model_info, OFF_MODEL_INFO_VEH_TYPE + 1) {
        return CompLookup::Unavailable;
    }
    let veh_type = unsafe { *((model_info + OFF_MODEL_INFO_VEH_TYPE) as *const u8) };
    let class_byte = unsafe { *((entity + OFF_VEH_CLASS_BYTE) as *const u8) };
    let class = classify_raw(Some(veh_type), Some(class_byte));
    if !class.is_road_or_bike() {
        return CompLookup::Gone;
    }
    let entity_id = unsafe { *((entity + OFF_ENTITY_ID) as *const u32) };
    if (entity_id & VEH_ID_KIND_MASK) != VEH_ID_KIND_VEHICLE {
        return CompLookup::Unavailable;
    }
    let steer_comp: extern "system" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + VEH_STEER_COMP.0) };
    let comp = steer_comp(entity_id);
    if !pool::readable(comp, 0x30) {
        return CompLookup::Unavailable;
    }
    CompLookup::Ready(class, entity_id, comp)
}

/// Fetches one float value from `comp` via `veh_ci_fetch` (`0x04EC2DA0`).
///
/// # Safety
/// Caller must hold the native lock, have verified [`available()`], and pass a
/// live control-input component pointer.
unsafe fn fetch_ci_float(base: usize, comp: usize, hash: u32) -> Option<f32> {
    let f: extern "system" fn(usize, *mut CiValue, u64) -> usize =
        unsafe { std::mem::transmute(base + VEH_CI_FETCH.0) };
    let mut out = CiValue::float(0.0);
    let ptr = f(comp, &mut out, ci_key64(hash));
    let (v, ty) = if ptr == (&raw const out) as usize {
        (out.v, out.ty & 0xFF)
    } else if pool::readable(ptr, 8) {
        let v = unsafe { *(ptr as *const f32) };
        let ty = u32::from(unsafe { *((ptr + 4) as *const u8) });
        (v, ty)
    } else {
        return None;
    };
    (ty == 0 && v.is_finite()).then_some(v)
}

/// Whether a key reads as on (a float over one half, or a nonzero int), via
/// `veh_ci_fetch`; `None` when it cannot be read.
///
/// # Safety
/// As [`fetch_ci_float`].
unsafe fn fetch_ci_on(base: usize, comp: usize, hash: u32) -> Option<bool> {
    let f: extern "system" fn(usize, *mut CiValue, u64) -> usize =
        unsafe { std::mem::transmute(base + VEH_CI_FETCH.0) };
    let mut out = CiValue::float(0.0);
    let ptr = f(comp, &mut out, ci_key64(hash));
    let (bits, ty) = if ptr == (&raw const out) as usize {
        (out.v.to_bits(), out.ty & 0xFF)
    } else if pool::readable(ptr, 8) {
        let bits = unsafe { *(ptr as *const u32) };
        let ty = u32::from(unsafe { *((ptr + 4) as *const u8) });
        (bits, ty)
    } else {
        return None;
    };
    ci_on(bits, ty)
}

/// A control value's on/off reading from its raw bits and type.
pub(crate) fn ci_on(bits: u32, ty: u32) -> Option<bool> {
    match ty {
        0 => {
            let v = f32::from_bits(bits);
            v.is_finite().then_some(v > 0.5)
        }
        1 => Some(bits != 0),
        _ => None,
    }
}

/// The value that switches a key on, in its definition's type.
pub(crate) fn ci_on_value(ty: u32) -> Option<CiValue> {
    match ty {
        0 => Some(CiValue::float(1.0)),
        1 => Some(CiValue { v: f32::from_bits(1), ty: 1, _pad: [0; 2] }),
        _ => None,
    }
}

/// The value type (0 float, 1 int) of `hash`'s definition on `comp`, if it has one.
///
/// # Safety
/// As [`probe_key_def`].
unsafe fn probe_key_type(base: usize, comp: usize, hash: u32) -> Option<u32> {
    let def_fn: extern "system" fn(usize, u64) -> usize =
        unsafe { std::mem::transmute(base + VEH_CI_DEF_OF.0) };
    let def = def_fn(comp, ci_key64(hash));
    if !pool::readable(def, 0x18) {
        return None;
    }
    let ty = unsafe { *(def as *const u32) };
    (ty <= 1).then_some(ty)
}

/// Writes `hash` on (in type `ty`) with `CI_FORCED` for this frame.
///
/// # Safety
/// As [`write_four`].
unsafe fn write_on(base: usize, entity_id: u32, hash: u32, ty: u32) {
    let Some(val) = ci_on_value(ty) else { return };
    let f: extern "system" fn(u32, u64, *const CiValue, u32) =
        unsafe { std::mem::transmute(base + VEH_CI_STORE.0) };
    f(entity_id, ci_key64(hash), &val, CI_FORCED);
}

/// Probes one key's `(min, max)` range and live `enabled` byte from `comp`.
///
/// # Safety
/// Caller must hold the native lock, have verified [`available()`], and pass a
/// live control-input component pointer.
unsafe fn probe_key_def(base: usize, comp: usize, hash: u32) -> (Option<(f32, f32)>, Option<u8>) {
    let def_fn: extern "system" fn(usize, u64) -> usize =
        unsafe { std::mem::transmute(base + VEH_CI_DEF_OF.0) };
    let def = def_fn(comp, ci_key64(hash));
    let range = if pool::readable(def, 0x18) {
        let min = unsafe { *((def + 0x08) as *const f32) };
        let max = unsafe { *((def + 0x0C) as *const f32) };
        (min.is_finite() && max.is_finite() && min <= max).then_some((min, max))
    } else {
        None
    };

    let mut enabled = None;
    let count = (unsafe { *((comp + OFF_CI_VALUES_COUNT) as *const u32) }).min(64) as usize;
    let entries = unsafe { *((comp + OFF_CI_VALUES_PTR) as *const usize) };
    if count > 0 && pool::readable(entries, count * 16) {
        for k in 0..count {
            let e = entries + k * 16;
            if unsafe { *((e + 4) as *const u32) } == hash {
                enabled = Some(unsafe { *((e + 8 + 5) as *const u8) });
                break;
            }
        }
    }
    (range, enabled)
}

/// Calls `veh_set_ci_enabled_h(&GuidWords, hash, 1)` for each key in `keys`.
///
/// # Safety
/// Caller must hold the native lock, have verified [`available()`], and have
/// confirmed `veh` is a live Road/Bike vehicle.
unsafe fn enable_road_keys(base: usize, veh: Guid, keys: &[u32]) {
    let words = GuidWords([veh.low, veh.high]);
    let f: extern "system" fn(*const GuidWords, u64, u8) =
        unsafe { std::mem::transmute(base + VEH_SET_CI_ENABLED_H.0) };
    for &hash in keys {
        f(&words, u64::from(hash), 1);
    }
}

/// Writes all four Road/Bike control keys with `CI_FORCED` (`0x20000`).
///
/// # Safety
/// Caller must hold the native lock, have verified [`available()`], and pass a
/// validated Road/Bike `entity_id`.
unsafe fn write_four(base: usize, entity_id: u32, vals: [f32; 4]) {
    let f: extern "system" fn(u32, u64, *const CiValue, u32) =
        unsafe { std::mem::transmute(base + VEH_CI_STORE.0) };
    for (hash, v) in ROAD_CI_KEYS.into_iter().zip(vals) {
        let val = CiValue::float(v);
        f(entity_id, ci_key64(hash), &val, CI_FORCED);
    }
}

/// Reads the resolved `(steering, throttle, brake, handbrake)` inputs from our
/// own Road/Bike vehicle's control component. Returns `None` for non-road
/// vehicles or unsupported builds.
pub fn read_inputs(veh: Guid) -> Option<DriverInputs> {
    if !veh.is_some() || !available() {
        return None;
    }
    pool::with_native_lock(|base| {
        // SAFETY: `available()` verified all entry bytes and `with_native_lock`
        // holds the title's native lock; `resolve_road_comp` checks readability
        // and enforces `Road | Bike`.
        unsafe {
            let CompLookup::Ready(_class, _id, comp) = resolve_road_comp(base, veh) else {
                return None;
            };
            let fn_steer: extern "system" fn(usize) -> f32 =
                std::mem::transmute(base + VEH_GET_STEERING.0);
            let fn_thr: extern "system" fn(usize) -> f32 =
                std::mem::transmute(base + VEH_GET_THROTTLE.0);
            let fn_brk: extern "system" fn(usize) -> f32 =
                std::mem::transmute(base + VEH_GET_BRAKE.0);
            let fn_hb: extern "system" fn(usize) -> u8 =
                std::mem::transmute(base + VEH_GET_HANDBRAKE.0);
            let steer = fn_steer(comp);
            let throttle = fn_thr(comp);
            let brake = fn_brk(comp);
            if !steer.is_finite() || !throttle.is_finite() || !brake.is_finite() {
                return None;
            }
            Some(DriverInputs {
                steer: steer.clamp(-1.0, 1.0),
                throttle: throttle.clamp(-1.0, 1.0),
                brake: brake.clamp(0.0, 1.0),
                handbrake: (fn_hb(comp) & 1) != 0,
                burnout: fetch_ci_on(base, comp, CI_KEY_BURNOUT) == Some(true),
            })
        }
    })
    .flatten()
}

/// Whether this frame writes the `burnout` key, and in what type: its
/// definition is looked for once a copy; it is written only while the driver
/// does a burnout (`want`), on a car that has the key, and switched on first
/// if the car had it off. Left alone, it falls back to its default next frame.
fn burnout_write(
    st: &mut CarInputState,
    want: bool,
    probe: impl FnOnce() -> (Option<u32>, Option<u8>),
    enable: impl FnOnce(),
) -> Option<u32> {
    if !st.burnout_probed {
        st.burnout_probed = true;
        let (ty, enabled) = probe();
        st.burnout_ty = ty;
        st.burnout_disabled = enabled == Some(0);
    }
    if !want {
        return None;
    }
    let ty = st.burnout_ty?;
    if st.burnout_disabled {
        st.burnout_disabled = false;
        enable();
    }
    Some(ty)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ApplyOutcome {
    /// `write_four` succeeded; persist state and cancel any pending release retry.
    Applied,
    /// Recovery/readback failed; persist `fallback = true` and fall back to legacy controls.
    Fallback,
    /// Entity is confirmed gone or non-Road/Bike; purge state and any pending release.
    Gone,
    /// Transient lookup or lock failure; leave state and any pending release intact.
    Unavailable,
}

#[allow(clippy::too_many_arguments)]
fn apply_step(
    st: &mut CarInputState,
    lookup: CompLookup,
    vals: [f32; 4],
    mut probe_def: impl FnMut(usize, u32) -> (Option<(f32, f32)>, Option<u8>),
    mut read_back: impl FnMut(usize) -> Option<[f32; 4]>,
    mut enable_keys: impl FnMut(&[u32]),
    mut write_vals: impl FnMut(u32, [f32; 4]),
) -> ApplyOutcome {
    let CompLookup::Ready(class, entity_id, comp) = lookup else {
        return match lookup {
            CompLookup::Gone => ApplyOutcome::Gone,
            CompLookup::Unavailable => ApplyOutcome::Unavailable,
            CompLookup::Ready(..) => unreachable!(),
        };
    };
    if !st.defs_probed {
        st.defs_probed = true;
        let mut disabled = [0u32; 4];
        let mut disabled_n = 0usize;
        for (idx, hash) in ROAD_CI_KEYS.into_iter().enumerate() {
            let (range, enabled) = probe_def(comp, hash);
            if let Some(r) = range {
                st.ranges[idx] = Some(r);
            }
            if enabled == Some(0) {
                disabled[disabled_n] = hash;
                disabled_n += 1;
            }
        }
        if disabled_n > 0 {
            st.enable_tried = true;
            enable_keys(&disabled[..disabled_n]);
        }
    }

    if st.last_written.is_some() {
        let got = read_back(comp);
        st.record_readback(got);
    }

    if should_run_ci_readback_enable(class, st.consecutive_misses, st.enable_tried) {
        st.enable_tried = true;
        st.consecutive_misses = 0;
        enable_keys(&ROAD_CI_KEYS);
    }

    if should_fallback_to_legacy(st.consecutive_misses, st.enable_tried) {
        st.fallback = true;
        st.last_written = None;
        return ApplyOutcome::Fallback;
    }

    write_vals(entity_id, vals);
    st.active = true;
    st.last_written = Some(vals);
    ApplyOutcome::Applied
}

fn apply_with(
    store: &Mutex<Option<Store>>,
    veh: Guid,
    inputs: DriverInputs,
    run: impl FnOnce(&mut CarInputState, [f32; 4]) -> ApplyOutcome,
    prime_engine: impl FnOnce(),
) -> bool {
    let mut st = {
        let guard = store.lock().unwrap_or_else(PoisonError::into_inner);
        guard
            .as_ref()
            .and_then(|s| s.states.get(&veh).copied())
            .unwrap_or_default()
    };
    if st.fallback {
        return false;
    }
    let vals = clamp_inputs(inputs);
    let outcome = run(&mut st, vals);
    match outcome {
        ApplyOutcome::Applied => {
            if !st.engine_primed {
                st.engine_primed = true;
                prime_engine();
            }
            let mut guard = store.lock().unwrap_or_else(PoisonError::into_inner);
            let s = guard.get_or_insert_with(Store::default);
            s.pending_releases.remove(&veh);
            s.states.insert(veh, st);
            true
        }
        ApplyOutcome::Fallback => {
            let mut guard = store.lock().unwrap_or_else(PoisonError::into_inner);
            guard
                .get_or_insert_with(Store::default)
                .states
                .insert(veh, st);
            false
        }
        ApplyOutcome::Gone => {
            let mut guard = store.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(s) = guard.as_mut() {
                s.pending_releases.remove(&veh);
                s.states.remove(&veh);
            }
            false
        }
        ApplyOutcome::Unavailable => false,
    }
}

/// Applies remote [`DriverInputs`] to a Road/Bike copy every frame with
/// `CI_FORCED` (`0x20000`), including key-def probing, 60-frame readback enable
/// recovery, fallback to legacy controls after failed recovery or sustained
/// unavailable readbacks, and one-time `SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED`.
///
/// Returns `true` when the control component accepted the write (so the caller
/// skips `SET_VEHICLE_STEER_BIAS` and `SET_VEHICLE_HANDBRAKE`). Returns `false`
/// on aircraft, boats, non-road classes, unsupported builds, or after recovery
/// fails.
pub fn apply(m: &Mod, veh: Guid, inputs: DriverInputs) -> bool {
    if !veh.is_some() || !available() {
        return false;
    }
    apply_with(
        &STORE,
        veh,
        inputs,
        |st, vals| {
            pool::with_native_lock(|base| {
                // SAFETY: `available()` verified all entry bytes; `with_native_lock`
                // holds the native lock; no logging, allocation, or `m.call` occurs
                // inside this closure.
                unsafe {
                    let lookup = resolve_road_comp(base, veh);
                    let burnout = match &lookup {
                        CompLookup::Ready(_, _, comp) => burnout_write(
                            st,
                            inputs.burnout,
                            || (probe_key_type(base, *comp, CI_KEY_BURNOUT), probe_key_def(base, *comp, CI_KEY_BURNOUT).1),
                            || enable_road_keys(base, veh, &[CI_KEY_BURNOUT]),
                        ),
                        _ => None,
                    };
                    apply_step(
                        st,
                        lookup,
                        vals,
                        |comp, hash| probe_key_def(base, comp, hash),
                        |comp| {
                            Some([
                                fetch_ci_float(base, comp, CI_KEY_STEERING)?,
                                fetch_ci_float(base, comp, CI_KEY_THROTTLE)?,
                                fetch_ci_float(base, comp, CI_KEY_BRAKE)?,
                                fetch_ci_float(base, comp, CI_KEY_HANDBRAKE)?,
                            ])
                        },
                        |keys| enable_road_keys(base, veh, keys),
                        |entity_id, v| {
                            write_four(base, entity_id, v);
                            if let Some(ty) = burnout {
                                write_on(base, entity_id, CI_KEY_BURNOUT, ty);
                            }
                        },
                    )
                }
            })
            .unwrap_or(ApplyOutcome::Unavailable)
        },
        || {
            // Outside the native lock: `m.call` acquires the lock itself.
            m.call(
                n::SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED,
                &Args::new().guid(veh).bool(true),
            );
        },
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReleaseOutcome {
    /// Neutral write ran on the live control component.
    Written,
    /// Entity is confirmed absent (or no longer a Road/Bike vehicle).
    EntityGone,
    /// Transient failure acquiring native context or resolving the component.
    Retry,
}

#[inline]
const fn neutral_vals(leave_parked: bool) -> [f32; 4] {
    [0.0, 0.0, 0.0, if leave_parked { 1.0 } else { 0.0 }]
}

fn try_release_live(veh: Guid, vals: [f32; 4]) -> ReleaseOutcome {
    if !veh.is_some() {
        return ReleaseOutcome::EntityGone;
    }
    if !available() {
        return ReleaseOutcome::Retry;
    }
    pool::with_native_lock(|base| {
        // SAFETY: `available()` verified all entry bytes; `resolve_road_comp`
        // re-checks that `veh` is still a live Road/Bike entity before writing.
        unsafe {
            match resolve_road_comp(base, veh) {
                CompLookup::Ready(_class, entity_id, _comp) => {
                    write_four(base, entity_id, vals);
                    ReleaseOutcome::Written
                }
                CompLookup::Gone => ReleaseOutcome::EntityGone,
                CompLookup::Unavailable => ReleaseOutcome::Retry,
            }
        }
    })
    .unwrap_or(ReleaseOutcome::Retry)
}

fn finalize_state(states: &mut HashMap<Guid, CarInputState>, veh: Guid, remove: bool) {
    if remove {
        states.remove(&veh);
    } else if let Some(st) = states.get_mut(&veh) {
        st.active = false;
        st.last_written = None;
    }
}

fn release_expired(attempts: u32, started_at: Instant, now: Instant) -> bool {
    attempts >= CI_RELEASE_MAX_ATTEMPTS
        || now.saturating_duration_since(started_at) >= CI_RELEASE_RETRY_WINDOW
}

#[allow(clippy::too_many_arguments)]
fn finish_release(
    store: &mut Store,
    veh: Guid,
    leave_parked: bool,
    remove: bool,
    attempts: u32,
    started_at: Instant,
    now: Instant,
    outcome: ReleaseOutcome,
) {
    match outcome {
        ReleaseOutcome::Written => {
            store.pending_releases.remove(&veh);
            finalize_state(&mut store.states, veh, remove);
        }
        ReleaseOutcome::EntityGone => {
            store.pending_releases.remove(&veh);
            store.states.remove(&veh);
        }
        ReleaseOutcome::Retry => {
            if let Some(st) = store.states.get_mut(&veh) {
                st.last_written = None;
            }
            if release_expired(attempts, started_at, now) {
                store.pending_releases.remove(&veh);
                finalize_state(&mut store.states, veh, remove);
            } else {
                store.pending_releases.insert(
                    veh,
                    PendingRelease {
                        leave_parked,
                        remove,
                        attempts,
                        started_at,
                    },
                );
            }
        }
    }
}

fn release_with(
    store: &Mutex<Option<Store>>,
    veh: Guid,
    leave_parked: bool,
    remove: bool,
    now: Instant,
    attempt: impl FnOnce(Guid, [f32; 4]) -> ReleaseOutcome,
) -> bool {
    let setup = {
        let mut guard = store.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(s) = guard.as_mut() else {
            return false;
        };
        if let Some(prev) = s.pending_releases.get(&veh).copied() {
            let effective_remove = prev.remove || remove;
            if release_expired(prev.attempts, prev.started_at, now) {
                s.pending_releases.remove(&veh);
                finalize_state(&mut s.states, veh, effective_remove);
                None
            } else {
                Some((prev.attempts, prev.started_at, effective_remove))
            }
        } else {
            match s.states.get(&veh) {
                Some(st) if st.active => Some((0, now, remove)),
                Some(_) => {
                    if remove {
                        s.states.remove(&veh);
                    }
                    None
                }
                None => None,
            }
        }
    };
    let Some((prev_attempts, started_at, effective_remove)) = setup else {
        return false;
    };
    let outcome = attempt(veh, neutral_vals(leave_parked));
    let mut guard = store.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(s) = guard.as_mut() {
        finish_release(
            s,
            veh,
            leave_parked,
            effective_remove,
            prev_attempts.saturating_add(1),
            started_at,
            now,
            outcome,
        );
    }
    outcome != ReleaseOutcome::Retry
}

fn tick_retries_with(
    store: &Mutex<Option<Store>>,
    now: Instant,
    attempt: impl FnMut(Guid, [f32; 4]) -> ReleaseOutcome,
) {
    tick_retries_checked(store, now, |_| true, attempt);
}

/// Retries queued releases. `park_ok` is asked again at every attempt: a queued
/// "leave it parked" release goes out neutral once the local player may be driving
/// (or that is unknown), so a takeover between attempts never gets a handbrake.
fn tick_retries_checked(
    store: &Mutex<Option<Store>>,
    now: Instant,
    mut park_ok: impl FnMut(Guid) -> bool,
    mut attempt: impl FnMut(Guid, [f32; 4]) -> ReleaseOutcome,
) {
    let due: Vec<(Guid, PendingRelease)> = {
        let mut guard = store.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(s) = guard.as_mut() else {
            return;
        };
        if s.pending_releases.is_empty() {
            return;
        }
        let mut expired = Vec::new();
        let mut ready = Vec::new();
        for (&veh, &pending) in &s.pending_releases {
            if release_expired(pending.attempts, pending.started_at, now) {
                expired.push((veh, pending.remove));
            } else {
                ready.push((veh, pending));
            }
        }
        for (veh, remove) in expired {
            s.pending_releases.remove(&veh);
            finalize_state(&mut s.states, veh, remove);
        }
        ready
    };
    for (veh, mut pending) in due {
        if pending.leave_parked && !park_ok(veh) {
            pending.leave_parked = false;
            let mut guard = store.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(p) = guard.as_mut().and_then(|s| s.pending_releases.get_mut(&veh)) {
                p.leave_parked = false;
            }
        }
        let outcome = attempt(veh, neutral_vals(pending.leave_parked));
        let mut guard = store.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(s) = guard.as_mut() else {
            continue;
        };
        let Some(current) = s.pending_releases.get(&veh).copied() else {
            continue;
        };
        finish_release(
            s,
            veh,
            current.leave_parked,
            current.remove,
            current.attempts.saturating_add(1),
            current.started_at,
            now,
            outcome,
        );
    }
}

/// If `veh` was actively driven via `carinput`, writes neutral inputs once
/// (`steer=0, throttle=0, brake=0, handbrake=leave_parked`) so `ci_resolve`
/// clears stale/latched values. Transient failures queue bounded retries
/// processed by [`tick`] on the game thread.
pub fn release(veh: Guid, leave_parked: bool, remove: bool) {
    let _ = release_with(
        &STORE,
        veh,
        leave_parked,
        remove,
        Instant::now(),
        try_release_live,
    );
}

/// Retries queued neutral releases on the game thread up to
/// [`CI_RELEASE_MAX_ATTEMPTS`] or [`CI_RELEASE_RETRY_WINDOW`]. Whether a release
/// may still leave the car parked is checked again at each attempt.
pub fn tick(m: &Mod) {
    tick_retries_checked(
        &STORE,
        Instant::now(),
        |veh| crate::drive::may_leave_parked(crate::drive::local_driver_now(m, veh)),
        try_release_live,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crash_guard_over_the_key_lookup_still_counts_as_that_function() {
        // crashfix guards this very entry since build 182; car inputs were
        // turned off everywhere because its bytes no longer matched.
        use crate::native_guards as guards;
        assert_eq!(guards::CONTROL_AT, VEH_CI_DEF_OF.0);
        let stub = guards::nothing(&guards::CONTROL_BYTES, 0x1_4000_0000);
        assert!(wraps(&stub, &VEH_CI_DEF_OF.1));
        assert_eq!(guard_stub(&guards::jump(0x7FF6_1234_5678)), Some(0x7FF6_1234_5678));
        // The unguarded entry is not a jump; a guard over another function,
        // or a jump to code that is not the guard, does not count.
        assert_eq!(guard_stub(VEH_CI_DEF_OF.1[..14].try_into().unwrap()), None);
        assert!(!wraps(&stub, &VEH_CI_FETCH.1));
        assert!(!wraps(&VEH_CI_DEF_OF.1, &VEH_CI_DEF_OF.1));
        assert!(!wraps(&stub[..20], &VEH_CI_DEF_OF.1));
    }

    #[test]
    fn ci_value_is_16_byte_aligned_for_vmovaps() {
        assert_eq!(std::mem::align_of::<CiValue>(), 16);
        assert_eq!(std::mem::size_of::<CiValue>(), 16);
        let v = CiValue::float(0.75);
        assert_eq!(v.v, 0.75);
        assert_eq!(v.ty, 0);
        assert_eq!(ci_key64(CI_KEY_STEERING), 0x74D5_E091_0000_0000);
        assert_eq!(ci_key64(CI_KEY_THROTTLE), 0xEA01_51DC_0000_0000);
        assert_eq!(ci_key64(CI_KEY_BRAKE), 0x0E83_633C_0000_0000);
        assert_eq!(ci_key64(CI_KEY_HANDBRAKE), 0x281E_61A5_0000_0000);
    }

    #[test]
    fn classify_gates_carinput_strictly_to_road_and_bike() {
        for class_byte in 0..=6 {
            assert_eq!(classify_raw(Some(0), Some(class_byte)), VehicleClass::Road);
            assert_eq!(classify_raw(Some(2), Some(class_byte)), VehicleClass::Road);
            assert_eq!(classify_raw(Some(7), Some(class_byte)), VehicleClass::Bike);
            assert!(classify_raw(Some(0), Some(class_byte)).is_road_or_bike());
            assert!(classify_raw(Some(7), Some(class_byte)).is_road_or_bike());
        }
        // Class byte >= 7 or missing disqualifies Road/Bike.
        assert_eq!(classify_raw(Some(0), Some(7)), VehicleClass::Other);
        assert_eq!(classify_raw(Some(7), None), VehicleClass::Other);
        // Aircraft, boats, bicycles, trains, draft, unknown never pass.
        for (vt, expected) in [
            (Some(1), VehicleClass::Plane),
            (Some(6), VehicleClass::Plane),
            (Some(5), VehicleClass::Heli),
            (Some(9), VehicleClass::Boat),
            (Some(10), VehicleClass::Boat),
            (Some(11), VehicleClass::Boat),
            (Some(8), VehicleClass::Other),
            (Some(12), VehicleClass::Other),
            (Some(3), VehicleClass::Other),
            (None, VehicleClass::Other),
        ] {
            let c = classify_raw(vt, Some(0));
            assert_eq!(c, expected);
            assert!(!c.is_road_or_bike());
        }
    }

    #[test]
    fn readback_enable_fallback_fires_at_60_frames_only_on_road_and_bike() {
        assert!(!should_run_ci_readback_enable(
            VehicleClass::Road,
            59,
            false
        ));
        assert!(should_run_ci_readback_enable(
            VehicleClass::Road,
            60,
            false
        ));
        assert!(should_run_ci_readback_enable(
            VehicleClass::Bike,
            60,
            false
        ));
        // Prior enable attempt suppresses repeated enable calls.
        assert!(!should_run_ci_readback_enable(
            VehicleClass::Road,
            60,
            true
        ));
        // Never fires on aircraft, boats, or other.
        for cls in [
            VehicleClass::Heli,
            VehicleClass::Plane,
            VehicleClass::Boat,
            VehicleClass::Other,
        ] {
            assert!(!should_run_ci_readback_enable(cls, 120, false));
        }

        // Legacy fallback gate: only post-enable sustained real misses.
        assert!(!should_fallback_to_legacy(CI_RECOVERY_FAIL_FRAMES, false));
        assert!(!should_fallback_to_legacy(CI_RECOVERY_FAIL_FRAMES - 1, true));
        assert!(should_fallback_to_legacy(CI_RECOVERY_FAIL_FRAMES, true));
    }

    #[test]
    fn readback_tracks_wins_within_tolerance_and_key_def_ranges() {
        let mut st = CarInputState {
            ranges: [
                Some((-1.0, 1.0)),
                Some((0.0, 1.0)),
                Some((0.0, 1.0)),
                Some((0.0, 1.0)),
            ],
            last_written: Some([0.5, -0.4, 0.25, 1.0]),
            ..Default::default()
        };
        // Throttle clamped by KeyDef [0.0, 1.0] reads back as 0.0 -> real win.
        st.record_readback(Some([0.505, 0.0, 0.25, 1.0]));
        assert_eq!(
            (st.checked_frames, st.won_frames, st.consecutive_misses, st.unavailable_reads),
            (1, 1, 0, 0)
        );
        // Value outside tolerance is a real miss.
        st.record_readback(Some([0.0, 0.0, 0.0, 0.0]));
        assert_eq!(
            (st.checked_frames, st.won_frames, st.consecutive_misses, st.unavailable_reads),
            (2, 1, 1, 0)
        );
        // Missing readback increments unavailable_reads without resetting consecutive_misses.
        st.record_readback(None);
        assert_eq!(
            (st.checked_frames, st.won_frames, st.consecutive_misses, st.unavailable_reads),
            (2, 1, 1, 1)
        );
        // Matching neutral write + neutral readback is ignored (does not reset consecutive_misses),
        // though getting Some(_) clears unavailable_reads.
        st.last_written = Some([0.0, -0.5, 0.0, 0.0]); // throttle clamps to 0.0 -> neutral
        st.record_readback(Some([0.0, 0.0, 0.0, 0.0]));
        assert_eq!(
            (st.checked_frames, st.won_frames, st.consecutive_misses, st.unavailable_reads),
            (2, 1, 1, 0)
        );
        // Neutral write vs non-neutral readback is a real miss (stale/competing writer).
        st.record_readback(Some([0.4, 0.0, 0.0, 0.0]));
        assert_eq!(
            (st.checked_frames, st.won_frames, st.consecutive_misses, st.unavailable_reads),
            (3, 1, 2, 0)
        );
        // A real non-neutral win resets consecutive_misses.
        st.last_written = Some([0.5, 0.0, 0.0, 0.0]);
        st.record_readback(Some([0.5, 0.0, 0.0, 0.0]));
        assert_eq!(
            (st.checked_frames, st.won_frames, st.consecutive_misses, st.unavailable_reads),
            (4, 2, 0, 0)
        );
    }

    #[test]
    fn clamp_inputs_sanitizes_non_finite_and_bounds() {
        let vals = clamp_inputs(DriverInputs {
            steer: f32::NAN,
            throttle: 2.5,
            brake: -0.5,
            handbrake: true,
            burnout: false,
        });
        assert_eq!(vals, [0.0, 1.0, 0.0, 1.0]);
    }

    #[test]
    fn neutral_then_60_missed_turns_triggers_enable_and_falls_back_on_failed_recovery() {
        let veh = Guid { low: 11, high: 22 };
        let neutral = DriverInputs::default();
        let turn = DriverInputs {
            steer: 0.6,
            throttle: 0.4,
            brake: 0.0,
            handbrake: false,
            burnout: false,
        };

        struct Harness {
            store: Mutex<Option<Store>>,
            enable_calls: Vec<Vec<u32>>,
            writes: Vec<[f32; 4]>,
            primes: u32,
        }
        impl Harness {
            fn new() -> Self {
                Self {
                    store: Mutex::new(None),
                    enable_calls: Vec::new(),
                    writes: Vec::new(),
                    primes: 0,
                }
            }
            fn step(&mut self, veh: Guid, class: VehicleClass, inputs: DriverInputs, got: Option<[f32; 4]>) -> bool {
                let enable_calls = &mut self.enable_calls;
                let writes = &mut self.writes;
                let primes = &mut self.primes;
                apply_with(
                    &self.store,
                    veh,
                    inputs,
                    |st, vals| {
                        apply_step(
                            st,
                            CompLookup::Ready(class, 0x4_0001, 0x1000),
                            vals,
                            |_, _| (Some((-1.0, 1.0)), Some(1)),
                            |_| got,
                            |keys| enable_calls.push(keys.to_vec()),
                            |_, v| writes.push(v),
                        )
                    },
                    || *primes += 1,
                )
            }
        }

        // 1. Neutral frames, then 60 missed turns -> enable runs -> sustained misses -> fallback.
        let mut h = Harness::new();

        // Several neutral frames with neutral readback must NOT count as wins or disable recovery.
        for _ in 0..5 {
            assert!(h.step(veh, VehicleClass::Road, neutral, Some([0.0, 0.0, 0.0, 0.0])));
        }
        assert_eq!(h.primes, 1);
        assert!(h.enable_calls.is_empty());
        {
            let guard = h.store.lock().unwrap();
            let st = guard.as_ref().unwrap().states.get(&veh).unwrap();
            assert_eq!((st.checked_frames, st.won_frames, st.consecutive_misses), (0, 0, 0));
            assert!(!st.enable_tried);
        }

        // First turning frame: previous write was neutral -> neutral-neutral ignored, writes turn.
        assert!(h.step(veh, VehicleClass::Road, turn, Some([0.0, 0.0, 0.0, 0.0])));
        assert!(h.enable_calls.is_empty());

        // 59 missed turn readbacks: still below the 60-frame enable threshold.
        for _ in 0..(CI_ENABLE_FALLBACK_FRAMES - 1) {
            assert!(h.step(veh, VehicleClass::Road, turn, Some([0.0, 0.0, 0.0, 0.0])));
        }
        assert!(h.enable_calls.is_empty());

        // 60th missed turn readback: enable recovery fires once, still writes to test recovery.
        assert!(h.step(veh, VehicleClass::Road, turn, Some([0.0, 0.0, 0.0, 0.0])));
        assert_eq!(h.enable_calls, vec![ROAD_CI_KEYS.to_vec()]);

        // Post-enable misses below CI_RECOVERY_FAIL_FRAMES still give recovery its window.
        for _ in 0..(CI_RECOVERY_FAIL_FRAMES - 1) {
            assert!(h.step(veh, VehicleClass::Road, turn, Some([0.0, 0.0, 0.0, 0.0])));
        }
        assert_eq!(h.enable_calls.len(), 1);
        let writes_before_fallback = h.writes.len();

        // Next missed readback exhausts recovery: `apply` returns false and skips writing.
        assert!(!h.step(veh, VehicleClass::Road, turn, Some([0.0, 0.0, 0.0, 0.0])));
        assert_eq!(h.writes.len(), writes_before_fallback);
        {
            let guard = h.store.lock().unwrap();
            let st = guard.as_ref().unwrap().states.get(&veh).unwrap();
            assert!(st.fallback);
            assert!(st.active);
            assert_eq!(st.last_written, None);
        }

        // Subsequent frames return false immediately without touching the component.
        assert!(!apply_with(
            &h.store,
            veh,
            turn,
            |_, _| panic!("fallback state must short-circuit without touching component"),
            || panic!("must not re-prime"),
        ));

        // 2. Recovery succeeds when readback matches after the 60-frame enable.
        let mut ok = Harness::new();
        assert!(ok.step(veh, VehicleClass::Bike, neutral, Some([0.0, 0.0, 0.0, 0.0])));
        assert!(ok.step(veh, VehicleClass::Bike, turn, Some([0.0, 0.0, 0.0, 0.0])));
        for _ in 0..CI_ENABLE_FALLBACK_FRAMES {
            assert!(ok.step(veh, VehicleClass::Bike, turn, Some([0.0, 0.0, 0.0, 0.0])));
        }
        assert_eq!(ok.enable_calls.len(), 1);
        // Enabling fixed it: readback now matches the written turn.
        assert!(ok.step(veh, VehicleClass::Bike, turn, Some([0.6, 0.4, 0.0, 0.0])));
        let guard = ok.store.lock().unwrap();
        let st = guard.as_ref().unwrap().states.get(&veh).unwrap();
        assert!(!st.fallback);
        assert_eq!(st.consecutive_misses, 0);
        assert_eq!(st.won_frames, 1);
    }

    #[test]
    fn readbacks_that_come_back_empty_never_turn_the_inputs_off() {
        let veh = Guid { low: 15, high: 26 };
        let store = Mutex::new(None);
        let turn = DriverInputs {
            steer: 0.5,
            throttle: 0.2,
            brake: 0.0,
            handbrake: false,
            burnout: false,
        };
        let mut writes = 0u32;
        let step = |got: Option<[f32; 4]>, writes: &mut u32| {
            apply_with(
                &store,
                veh,
                turn,
                |st, vals| {
                    apply_step(
                        st,
                        CompLookup::Ready(VehicleClass::Road, 0x4_0003, 0x3000),
                        vals,
                        |_, _| (Some((-1.0, 1.0)), Some(1)),
                        |_| got,
                        |_| panic!("unavailable reads must not call enable_road_keys"),
                        |_, _| *writes += 1,
                    )
                },
                || {},
            )
        };

        // In the game every readback on a remote copy came back empty while
        // the written inputs turned its wheels; it used to fall back after 60
        // such frames (a second) to steer bias, full lock or none.
        assert!(step(None, &mut writes));
        for _ in 0..600 {
            assert!(step(None, &mut writes));
        }
        assert_eq!(writes, 601);
        let st = *store.lock().unwrap().as_ref().unwrap().states.get(&veh).unwrap();
        assert_eq!((st.fallback, st.unavailable_reads), (false, 600));
        // A readback that does come back still resets the count.
        assert!(step(Some([0.5, 0.2, 0.0, 0.0]), &mut writes));
        assert_eq!(store.lock().unwrap().as_ref().unwrap().states.get(&veh).unwrap().unavailable_reads, 0);
    }

    #[test]
    fn a_local_takeover_between_attempts_gets_no_handbrake_from_the_retry() {
        let veh = Guid { low: 43, high: 7 };
        let t0 = Instant::now();
        let store = Mutex::new(Some(Store {
            states: HashMap::from([(
                veh,
                CarInputState { active: true, engine_primed: true, defs_probed: true, ..Default::default() },
            )]),
            pending_releases: HashMap::new(),
        }));
        let mut writes = Vec::new();
        // A parked release (handbrake on) fails once and is queued.
        assert!(!release_with(&store, veh, true, false, t0, |_, vals| {
            writes.push(vals);
            ReleaseOutcome::Retry
        }));
        assert_eq!(writes, vec![[0.0, 0.0, 0.0, 1.0]]);
        // The local player takes the wheel before the retry: it goes out neutral,
        // and stays neutral on later attempts even if the check could not be made.
        let mut asked = 0;
        tick_retries_checked(
            &store,
            t0 + Duration::from_millis(16),
            |_| {
                asked += 1;
                false
            },
            |_, vals| {
                writes.push(vals);
                ReleaseOutcome::Retry
            },
        );
        assert_eq!(asked, 1);
        tick_retries_checked(&store, t0 + Duration::from_millis(32), |_| true, |_, vals| {
            writes.push(vals);
            ReleaseOutcome::Written
        });
        assert_eq!(writes[1..], [[0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0]]);
        assert!(store.lock().unwrap().as_ref().unwrap().pending_releases.is_empty());

        // No takeover: the queued retry keeps the car parked.
        let store = Mutex::new(Some(Store {
            states: HashMap::from([(
                veh,
                CarInputState { active: true, engine_primed: true, defs_probed: true, ..Default::default() },
            )]),
            pending_releases: HashMap::new(),
        }));
        let mut last = None;
        let _ = release_with(&store, veh, true, false, t0, |_, _| ReleaseOutcome::Retry);
        tick_retries_checked(&store, t0 + Duration::from_millis(16), |_| true, |_, vals| {
            last = Some(vals);
            ReleaseOutcome::Written
        });
        assert_eq!(last, Some([0.0, 0.0, 0.0, 1.0]));
    }

    #[test]
    fn queued_release_retries_preserve_parking_cancel_on_reacquire_purge_on_gone_and_stop_at_bound() {
        let veh = Guid { low: 42, high: 7 };
        let t0 = Instant::now();
        let initial = CarInputState {
            active: true,
            engine_primed: true,
            defs_probed: true,
            last_written: Some([0.5, 0.8, 0.0, 0.0]),
            ..Default::default()
        };
        let make_store = |st: CarInputState| {
            Mutex::new(Some(Store {
                states: HashMap::from([(veh, st)]),
                pending_releases: HashMap::new(),
            }))
        };

        // 1. One failure, then per-tick retry success, preserving `leave_parked = true`.
        let store = make_store(initial);
        let mut attempts = Vec::new();
        assert!(!release_with(&store, veh, true, true, t0, |v, vals| {
            attempts.push((v, vals));
            ReleaseOutcome::Retry
        }));
        {
            let guard = store.lock().unwrap();
            let s = guard.as_ref().unwrap();
            assert!(s.states.get(&veh).unwrap().active);
            assert_eq!(s.states.get(&veh).unwrap().last_written, None);
            let pending = s.pending_releases.get(&veh).unwrap();
            assert!(pending.leave_parked);
            assert!(pending.remove);
            assert_eq!(pending.attempts, 1);
        }
        tick_retries_with(&store, t0 + Duration::from_millis(16), |v, vals| {
            attempts.push((v, vals));
            ReleaseOutcome::Written
        });
        assert_eq!(
            attempts,
            vec![(veh, [0.0, 0.0, 0.0, 1.0]), (veh, [0.0, 0.0, 0.0, 1.0])]
        );
        {
            let guard = store.lock().unwrap();
            let s = guard.as_ref().unwrap();
            assert!(!s.states.contains_key(&veh));
            assert!(s.pending_releases.is_empty());
        }
        // Further ticks are a no-op once succeeded.
        tick_retries_with(&store, t0 + Duration::from_millis(32), |_, _| {
            panic!("already released")
        });

        // 2. Fallback release (`remove = false`) preserves probed metadata after retry succeeds.
        let store = make_store(initial);
        assert!(!release_with(&store, veh, false, false, t0, |_, _| {
            ReleaseOutcome::Retry
        }));
        tick_retries_with(&store, t0 + Duration::from_millis(16), |v, vals| {
            assert_eq!((v, vals), (veh, [0.0, 0.0, 0.0, 0.0]));
            ReleaseOutcome::Written
        });
        {
            let guard = store.lock().unwrap();
            let s = guard.as_ref().unwrap();
            let st = s.states.get(&veh).unwrap();
            assert!(!st.active);
            assert!(st.engine_primed);
            assert!(st.defs_probed);
            assert!(s.pending_releases.is_empty());
        }

        // 3. Cancelled on re-acquire (`apply` succeeds), NOT cancelled on `Unavailable`.
        let store = make_store(initial);
        assert!(!release_with(&store, veh, true, false, t0, |_, _| {
            ReleaseOutcome::Retry
        }));
        assert!(!apply_with(
            &store,
            veh,
            DriverInputs::default(),
            |_, _| ApplyOutcome::Unavailable,
            || {},
        ));
        assert!(store.lock().unwrap().as_ref().unwrap().pending_releases.contains_key(&veh));
        assert!(apply_with(
            &store,
            veh,
            DriverInputs { steer: 0.3, throttle: 0.5, brake: 0.0, handbrake: false, burnout: false },
            |st, vals| {
                apply_step(
                    st,
                    CompLookup::Ready(VehicleClass::Road, 0x4_0010, 0x4000),
                    vals,
                    |_, _| (None, Some(1)),
                    |_| None,
                    |_| {},
                    |_, _| {},
                )
            },
            || {},
        ));
        assert!(store.lock().unwrap().as_ref().unwrap().pending_releases.is_empty());
        tick_retries_with(&store, t0 + Duration::from_millis(16), |_, _| {
            panic!("cancelled retry must not run")
        });

        // 4. Purged on confirmed destruction (`EntityGone` in retry and `CompLookup::Gone` in apply).
        let store = make_store(initial);
        assert!(!release_with(&store, veh, true, false, t0, |_, _| {
            ReleaseOutcome::Retry
        }));
        tick_retries_with(&store, t0 + Duration::from_millis(16), |_, _| {
            ReleaseOutcome::EntityGone
        });
        {
            let guard = store.lock().unwrap();
            let s = guard.as_ref().unwrap();
            assert!(s.pending_releases.is_empty());
            assert!(!s.states.contains_key(&veh));
        }
        tick_retries_with(&store, t0 + Duration::from_millis(32), |_, _| {
            panic!("purged retry must not run")
        });

        let store = make_store(initial);
        assert!(!release_with(&store, veh, true, false, t0, |_, _| {
            ReleaseOutcome::Retry
        }));
        assert!(!apply_with(
            &store,
            veh,
            DriverInputs::default(),
            |st, vals| {
                apply_step(
                    st,
                    CompLookup::Gone,
                    vals,
                    |_, _| unreachable!(),
                    |_| unreachable!(),
                    |_| unreachable!(),
                    |_, _| unreachable!(),
                )
            },
            || {},
        ));
        {
            let guard = store.lock().unwrap();
            let s = guard.as_ref().unwrap();
            assert!(s.pending_releases.is_empty());
            assert!(!s.states.contains_key(&veh));
        }

        // 5. Retries stop at CI_RELEASE_MAX_ATTEMPTS (30 total attempts).
        let store = make_store(initial);
        let mut total_attempts = 0u32;
        assert!(!release_with(&store, veh, true, true, t0, |_, vals| {
            assert_eq!(vals, [0.0, 0.0, 0.0, 1.0]);
            total_attempts += 1;
            ReleaseOutcome::Retry
        }));
        for i in 1..=(CI_RELEASE_MAX_ATTEMPTS + 5) {
            tick_retries_with(
                &store,
                t0 + Duration::from_millis(u64::from(i) * 16),
                |_, vals| {
                    assert_eq!(vals, [0.0, 0.0, 0.0, 1.0]);
                    total_attempts += 1;
                    ReleaseOutcome::Retry
                },
            );
        }
        assert_eq!(total_attempts, CI_RELEASE_MAX_ATTEMPTS);
        {
            let guard = store.lock().unwrap();
            let s = guard.as_ref().unwrap();
            assert!(s.pending_releases.is_empty());
            assert!(!s.states.contains_key(&veh));
        }

        // 6. Retries also stop at CI_RELEASE_RETRY_WINDOW (2 s).
        let store = make_store(initial);
        let mut time_attempts = 0u32;
        assert!(!release_with(&store, veh, true, true, t0, |_, _| {
            time_attempts += 1;
            ReleaseOutcome::Retry
        }));
        tick_retries_with(&store, t0 + CI_RELEASE_RETRY_WINDOW, |_, _| {
            time_attempts += 1;
            ReleaseOutcome::Retry
        });
        assert_eq!(time_attempts, 1);
        {
            let guard = store.lock().unwrap();
            let s = guard.as_ref().unwrap();
            assert!(s.pending_releases.is_empty());
            assert!(!s.states.contains_key(&veh));
        }

        // 7. Inactive entry with `remove = true` is cleaned up without writing.
        let inactive = CarInputState {
            active: false,
            engine_primed: true,
            ..Default::default()
        };
        let store = make_store(inactive);
        assert!(!release_with(&store, veh, false, true, t0, |_, _| {
            panic!("inactive vehicle must not write neutral inputs")
        }));
        assert!(!store.lock().unwrap().as_ref().unwrap().states.contains_key(&veh));
    }

    #[test]
    fn burnout_key_is_probed_once_and_written_only_during_a_burnout() {
        let mut st = CarInputState::default();
        let (mut probes, mut enables) = (0, 0);
        // No burnout: probed once, nothing written.
        assert_eq!(burnout_write(&mut st, false, || { probes += 1; (Some(0), Some(0)) }, || enables += 1), None);
        assert_eq!(burnout_write(&mut st, false, || { probes += 1; (Some(0), Some(0)) }, || enables += 1), None);
        assert_eq!((probes, enables), (1, 0));
        // A burnout: the key (float, switched off on this car) is enabled once, then written.
        assert_eq!(burnout_write(&mut st, true, || panic!("probed again"), || enables += 1), Some(0));
        assert_eq!(burnout_write(&mut st, true, || panic!("probed again"), || enables += 1), Some(0));
        assert_eq!(enables, 1);
        // A car without the key never writes it.
        let mut none = CarInputState::default();
        assert_eq!(burnout_write(&mut none, true, || (None, None), || panic!("nothing to enable")), None);
        assert_eq!(burnout_write(&mut none, true, || panic!("probed again"), || panic!("nothing to enable")), None);
        // An int-typed key is written as int 1.
        let mut int = CarInputState::default();
        assert_eq!(burnout_write(&mut int, true, || (Some(1), Some(1)), || panic!("already on")), Some(1));
    }

    #[test]
    fn on_values_round_trip_in_both_key_types() {
        for ty in [0, 1] {
            let v = ci_on_value(ty).expect("known type");
            assert_eq!(v.ty, ty);
            assert_eq!(ci_on(v.v.to_bits(), v.ty), Some(true));
        }
        assert_eq!(ci_on(0.0f32.to_bits(), 0), Some(false));
        assert_eq!(ci_on(0.4f32.to_bits(), 0), Some(false));
        assert_eq!(ci_on(0, 1), Some(false));
        assert_eq!(ci_on(f32::NAN.to_bits(), 0), None);
        assert_eq!(ci_on(1, 7), None);
        assert!(ci_on_value(2).is_none());
    }
}
