//! An NPC traffic copy left behind its moving owner, through the real
//! `steer_vehicle` against a scripted game whose car acts as the copies in
//! the 2026-12-12 22:18 session did: standing, it sleeps (velocity writes
//! and `ACTIVATE_PHYSICS` leave it reading 0), `SET_VEHICLE_FORWARD_SPEED`
//! sets it going (#28), and a teleport leaves it asleep with that frame's
//! pushes lost (car 195057 was put back four times, 3 s apart, never moving
//! in between). The owner drives 195057's logged speeds, 8.7 to 16.7 m/s,
//! from 15.3 m ahead. Runs in real time: `steer_vehicle` reads the clock.

use super::*;
use larp_mod_api::{Api, CommandFn, RawPad, RawRow, ScriptStartFn, TickFn, VERSION, natives as n};
use std::cell::RefCell;
use std::ffi::{c_char, c_void};

const PLAYER: Guid = Guid { low: 0x0bad_0001, high: 0x77 };
const MODEL: u64 = 0x0000_3c0f_fee0_0001;

#[derive(Default)]
struct Car {
    guid: Guid,
    driver: Guid,
    at: Vector3,
    heading: f32,
    velocity: Vector3,
    asleep: bool,
    moved_this_frame: bool,
    put_backs: Vec<Instant>,
    pushes: u32,
}

#[derive(Default)]
struct Host {
    car: Car,
    /// A parked car of this game's, not anyone's copy.
    parked: Option<(Guid, Vector3)>,
}
thread_local! {
    static HOST: RefCell<Host> = RefCell::new(Host::default());
}

fn guid_at(args: &[u64], i: usize) -> Guid { Guid { low: args[i], high: args[i + 1] } }
fn vector_at(args: &[u64], i: usize) -> Vector3 {
    Vector3::new(f32::from_bits(args[i] as u32), f32::from_bits((args[i] >> 32) as u32), f32::from_bits(args[i + 1] as u32))
}
fn write_vector(out: *mut u64, v: Vector3) {
    // SAFETY: the host's out buffer holds at least four words.
    unsafe {
        out.write(u64::from(v.x.to_bits()) | (u64::from(v.y.to_bits()) << 32));
        out.add(1).write(u64::from(v.z.to_bits()));
    }
}
fn write_guid(out: *mut u64, g: Guid) {
    // SAFETY: as above.
    unsafe {
        out.write(g.low);
        out.add(1).write(g.high);
    }
}
fn write(out: *mut u64, v: u64) {
    // SAFETY: as above.
    unsafe { out.write(v) }
}
fn flat(a: Vector3, b: Vector3) -> f32 { (a.x - b.x).hypot(a.y - b.y) }

extern "C" fn invoke(hash: u64, args: *const u64, count: u32, out: *mut u64) -> bool {
    HOST.with_borrow_mut(|h| {
        // SAFETY: the caller passes `count` argument slots.
        let a = unsafe { std::slice::from_raw_parts(args, count as usize) };
        // SAFETY: the host's out buffer holds at least four words.
        unsafe { std::ptr::write_bytes(out, 0, 4) };
        let car = &mut h.car;
        let is_car = |i: usize| a.len() > i + 1 && guid_at(a, i) == car.guid;
        match hash {
            n::PLAYER_PED_ID => write_guid(out, PLAYER),
            // Our player stands far off, on foot.
            n::IS_PED_IN_ANY_VEHICLE => {}
            n::GET_ENTITY_COORDS => {
                let g = guid_at(a, 0);
                if g == car.guid || g == car.driver { write_vector(out, car.at) }
                else if g == PLAYER { write_vector(out, Vector3::new(900.0, 900.0, 30.0)) }
                else { return false }
            }
            n::GET_ENTITY_VELOCITY if is_car(0) => write_vector(out, car.velocity),
            n::GET_ENTITY_SPEED if is_car(0) => write(out, u64::from(car.velocity.x.hypot(car.velocity.y).to_bits())),
            // A sleeping car, or one moved this frame, ignores velocity writes.
            n::SET_ENTITY_VELOCITY if is_car(0) => {
                if !car.asleep && !car.moved_this_frame { car.velocity = vector_at(a, 2); }
            }
            n::SET_VEHICLE_FORWARD_SPEED if is_car(0) => {
                if !car.moved_this_frame {
                    let speed = f32::from_bits(a[2] as u32);
                    let (sin, cos) = car.heading.to_radians().sin_cos();
                    car.asleep = false;
                    car.velocity = Vector3::new(-sin * speed, cos * speed, 0.0);
                    car.pushes += 1;
                }
            }
            n::SET_ENTITY_COORDS if is_car(0) => {
                car.at = vector_at(a, 2);
                car.velocity = Vector3::new(0.0, 0.0, 0.0);
                car.asleep = true;
                car.moved_this_frame = true;
                car.put_backs.push(Instant::now());
            }
            n::GET_ENTITY_HEADING if is_car(0) => write(out, u64::from(car.heading.to_radians().to_bits())),
            n::SET_ENTITY_HEADING if is_car(0) => car.heading = f32::from_bits(a[2] as u32).to_degrees(),
            n::GET_ENTITY_ROTATION if is_car(0) => write_vector(out, Vector3::new(0.0, 0.0, car.heading.to_radians())),
            n::SET_ENTITY_ROTATION if is_car(0) => car.heading = vector_at(a, 2).z.to_degrees(),
            n::_GET_ENTITY_ANGULAR_VELOCITY | n::_SET_ENTITY_ANGULAR_VELOCITY | n::ACTIVATE_PHYSICS
            | n::SET_VEHICLE_STEER_BIAS | n::SET_VEHICLE_ENGINE_ON => {}
            n::GET_ENTITY_MODEL if is_car(0) => write(out, MODEL),
            n::DOES_ENTITY_EXIST => write(out, 1),
            n::IS_THIS_MODEL_A_HELI | n::IS_THIS_MODEL_A_PLANE | n::IS_THIS_MODEL_A_BOAT => {}
            n::GET_PED_IN_VEHICLE_SEAT if is_car(0) => {
                if a[2] as u32 as i32 == -1 { write_guid(out, car.driver) }
            }
            n::GET_VEHICLE_MAX_NUMBER_OF_PASSENGERS => write(out, 3),
            n::_IS_ENTITY_FROZEN | n::IS_ENTITY_STATIC | n::_IS_VEHICLE_BROUGHT_TO_HALT | n::IS_ENTITY_IN_AIR => {}
            n::HAS_COLLISION_LOADED_AROUND_ENTITY => write(out, 1),
            n::GET_CLOSEST_VEHICLE => {
                // Bounding boxes, not middles: the copy's own nose (2.4 m
                // ahead of its middle) counts as near a point in front of it.
                let (point, radius) = (vector_at(a, 0), f32::from_bits(a[2] as u32));
                let mut near: Vec<(f32, Guid)> = Vec::new();
                let own = flat(point, car.at);
                if own <= radius + 2.4 { near.push((own, car.guid)); }
                if let Some((g, at)) = h.parked {
                    let d = flat(point, at);
                    if d <= radius + 2.4 { near.push((d, g)); }
                }
                if let Some((_, g)) = near.into_iter().min_by(|x, y| x.0.total_cmp(&y.0)) { write_guid(out, g) }
            }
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

/// How a run went: put-backs, pushes, the last gap (m) and the copy's speed
/// against its owner's at the end.
struct Run { put_backs: usize, pushes: u32, gap: f32, speed: f32, owner: f32 }

/// The copy `id` (its car `low`), asleep 15.3 m behind its owner, steered
/// for `secs` at 30 Hz while the owner speeds up as 195057's did; `parked`
/// m ahead of the copy stands a parked car, if any.
fn drive(id: u32, low: u64, secs: f32, parked: Option<f32>) -> Run {
    let m = Mod::new(&API, "traffic-wake-test").unwrap();
    let veh = Guid { low, high: 0x5157 };
    let driver = Guid { low: low + 1, high: 0x5157 };
    HOST.with_borrow_mut(|h| {
        *h = Host::default();
        h.car = Car { guid: veh, driver, asleep: true, ..Car::default() };
        h.parked = parked.map(|d| (Guid { low: low + 2, high: 0x5157 }, Vector3::new(0.0, d, 0.0)));
    });
    let mut p = Puppet::new();
    p.ped = Slot::Have { guid: driver, model: 0x0000_0000_aaaa_0001 };
    let dt = 1.0 / 30.0;
    let frames = (secs / dt) as u32;
    let mut owner_y = 15.3f32;
    let mut speed = 8.7f32;
    for frame in 0..frames {
        // 8.7 m/s to 16.7 m/s over nine seconds (195057's recover lines).
        speed = 8.7 + 8.0 * (frame as f32 * dt / 9.0).min(1.0);
        owner_y += speed * dt;
        let s = PlayerState {
            pos: [0.0, owner_y, 0.0],
            heading: 0.0,
            speed,
            velocity: [0.0, speed, 0.0],
            vehicle: MODEL,
            flags: flags::IN_VEHICLE | flags::DRIVER | flags::ENGINE,
            seat: -1,
            ..PlayerState::default()
        };
        steer_vehicle(&m, &mut p, veh, &s, false, true, false, "npc_copy", id);
        // The frame's physics: an awake car goes at its velocity.
        HOST.with_borrow_mut(|h| {
            let car = &mut h.car;
            if !car.asleep {
                car.at = Vector3::new(car.at.x + car.velocity.x * dt, car.at.y + car.velocity.y * dt, car.at.z);
            }
            car.moved_this_frame = false;
        });
        std::thread::sleep(Duration::from_secs_f32(dt));
    }
    HOST.with_borrow(|h| Run {
        put_backs: h.car.put_backs.len(),
        pushes: h.car.pushes,
        gap: owner_y - h.car.at.y,
        speed: h.car.velocity.x.hypot(h.car.velocity.y),
        owner: speed,
    })
}

#[test]
fn a_stalled_traffic_copy_put_back_on_its_owners_road_drives_on() {
    // A parked car 6 m ahead of where it stalled: it cannot be woken there,
    // so it is put on its owner's road (as 195057 was), then must follow.
    let run = drive(195_057, 0x1950_5700, 8.0, Some(6.0));
    assert_eq!(run.put_backs, 1, "put back once, not every 3 s: {} put-backs, {} pushes", run.put_backs, run.pushes);
    assert!(run.pushes >= 1);
    assert!(run.gap.abs() < 12.0, "still {:.1} m behind", run.gap);
    assert!((run.speed - run.owner).abs() < 5.0, "copy {:.1} m/s, owner {:.1} m/s", run.speed, run.owner);
}

#[test]
fn a_sleeping_traffic_copy_with_a_clear_lane_is_woken_without_a_put_back() {
    let run = drive(195_058, 0x1950_5800, 6.0, None);
    assert_eq!(run.put_backs, 0, "{} put-backs, {} pushes", run.put_backs, run.pushes);
    assert!(run.pushes >= 1);
    assert!(run.gap.abs() < 12.0, "still {:.1} m behind", run.gap);
    assert!((run.speed - run.owner).abs() < 5.0, "copy {:.1} m/s, owner {:.1} m/s", run.speed, run.owner);
}
