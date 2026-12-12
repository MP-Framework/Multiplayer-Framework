//! A player's car copy whose first request came to nothing, through the real
//! `drive_slot` path against a scripted host: held, asked for again, its
//! model refused once, then requested.

use super::*;
use larp_mod_api::{Api, CommandFn, RawPad, RawRow, ScriptStartFn, TickFn, VERSION, natives as n};
use std::cell::RefCell;
use std::ffi::{c_char, c_void};

#[derive(Default)]
struct Host {
    loaded: bool,
    model_requests: u32,
}
thread_local! {
    static HOST: RefCell<Host> = RefCell::new(Host::default());
}
extern "C" fn invoke(hash: u64, _args: *const u64, _count: u32, out: *mut u64) -> bool {
    HOST.with_borrow_mut(|h| {
        // SAFETY: the host's out buffer holds at least four words.
        unsafe { std::ptr::write_bytes(out, 0, 4) };
        match hash {
            n::PLAYER_PED_ID => unsafe {
                out.write(100);
                out.add(1).write(200);
            },
            // Our player stands far from the spot, on foot.
            n::GET_ENTITY_COORDS => unsafe {
                out.write(u64::from(900.0f32.to_bits()) | (u64::from(900.0f32.to_bits()) << 32));
                out.add(1).write(u64::from(30.0f32.to_bits()));
            },
            n::IS_PED_IN_ANY_VEHICLE | n::GET_CLOSEST_VEHICLE => {}
            n::HAS_MODEL_LOADED => unsafe { out.write(u64::from(h.loaded)) },
            n::REQUEST_MODEL => h.model_requests += 1,
            _ => return false,
        }
        true
    })
}
extern "C" fn log(_module: *const c_char, _text: *const c_char) {}
macro_rules! unused {
    ($name:ident($($arg:ident: $ty:ty),*) -> $result:ty) => {
        extern "C" fn $name($($arg: $ty),*) -> $result {
            unreachable!("unexpected host callback")
        }
    };
}
unused!(register(_tick: TickFn, _user: *mut c_void) -> ());
unused!(key(_key: u32) -> bool);
unused!(native(_hash: u64) -> bool);
unused!(ticks() -> u64);
unused!(command(_name: *const c_char, _command: CommandFn, _user: *mut c_void) -> ());
unused!(reply(_text: *const c_char) -> ());
unused!(panel(_surface: u32, _columns: u16, _rows: *const RawRow, _count: u32) -> bool);
unused!(hide(_surface: u32) -> ());
unused!(notify(_text: *const c_char, _ms: u32) -> ());
unused!(toggle(_on: bool) -> ());
unused!(pad(_out: *mut RawPad) -> bool);
unused!(data() -> *const c_char);
unused!(seconds() -> f64);
unused!(script(_filter: ScriptStartFn, _user: *mut c_void) -> ());
unused!(typed(_out: *mut u32, _max: u32) -> u32);
static API: Api = Api {
    size: std::mem::size_of::<Api>() as u32,
    version: VERSION,
    log,
    on_tick: register,
    invoke,
    key_pressed: key,
    key_down: key,
    native_exists: native,
    tick_count: ticks,
    on_command: command,
    reply,
    show_panel: panel,
    hide_panel: hide,
    notify,
    capture_input: toggle,
    pad,
    pad_pressed: key,
    data_dir: data,
    on_unload: register,
    seconds,
    on_script_start: script,
    bare_content: toggle,
    want_text: toggle,
    typed,
};

fn held(key: VehicleKey, model: u64, age: Duration) {
    let since = Instant::now().checked_sub(age).unwrap_or_else(Instant::now);
    awaited().push(Awaited { probe: vehicle_binding::ProbeState::new(since), key, model, at: Vector3::new(0.0, 0.0, 30.0), since, before: None, direct: None });
}
fn waiting(key: VehicleKey) -> usize {
    awaited().iter().filter(|w| w.key == key).count()
}

#[test]
fn a_held_player_car_is_asked_for_again_and_its_failed_model_load_is_retried() {
    let m = Mod::new(&API, "held-vehicle-test").unwrap();
    let at = Vector3::new(0.0, 0.0, 30.0);
    let model = 0x0000_7e1d_c0ff_ee01u64;

    // Just held: it waits for its late answer, nothing new goes out.
    let fresh = VehicleKey::Player(91_001);
    held(fresh, model, Duration::ZERO);
    let mut slot = Slot::HeldVehicle { model };
    drive_slot(&m, &mut slot, Some(fresh), model, at, 0.0, None, false);
    assert!(matches!(slot, Slot::HeldVehicle { .. }), "{slot:?}");
    assert_eq!(waiting(fresh), 1);
    release_held(fresh, model);

    // Traffic copies keep their hold however old (another workstream's).
    let traffic = VehicleKey::Npc(91_002);
    held(traffic, model, Duration::from_secs(60));
    let mut slot = Slot::HeldVehicle { model };
    drive_slot(&m, &mut slot, Some(traffic), model, at, 0.0, None, true);
    assert!(matches!(slot, Slot::HeldVehicle { .. }), "{slot:?}");
    release_held(traffic, model);

    // A player's car held past its window and the retry wait: let go, and
    // the next tick asks again.
    let car = VehicleKey::Player(91_003);
    held(car, model, VehicleKey::Player(0).bind_window() + HELD_RETRY + Duration::from_secs(1));
    let mut slot = Slot::HeldVehicle { model };
    drive_slot(&m, &mut slot, Some(car), model, at, 0.0, None, false);
    assert!(matches!(slot, Slot::None), "{slot:?}");
    assert_eq!(waiting(car), 0, "the held request is gone");

    // Its model does not load at first: asked to load, nothing held, tried again.
    HOST.with_borrow_mut(|h| *h = Host { loaded: false, model_requests: 0 });
    drive_slot(&m, &mut slot, Some(car), model, at, 0.0, None, false);
    assert!(matches!(slot, Slot::None), "{slot:?}");
    assert_eq!(HOST.with_borrow(|h| h.model_requests), 1);

    // Loaded now: the request goes ahead to the pool read (none in a test,
    // so a three-second cooldown, never a hold).
    HOST.with_borrow_mut(|h| h.loaded = true);
    drive_slot(&m, &mut slot, Some(car), model, at, 0.0, None, false);
    assert!(matches!(slot, Slot::Failed { .. }), "{slot:?}");

    // A held slot with nothing on its way is never left waiting.
    let orphan = VehicleKey::Shared(91_004);
    let mut slot = Slot::HeldVehicle { model };
    drive_slot(&m, &mut slot, Some(orphan), model, at, 0.0, None, false);
    assert!(matches!(slot, Slot::None), "{slot:?}");
}
