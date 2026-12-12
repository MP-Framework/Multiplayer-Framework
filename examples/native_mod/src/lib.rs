//! A small mod that calls the game's natives: F6 opens a menu that marks the
//! map, makes a car and goes back to a saved place. `mod where` in the
//! console says where you are. The guide: docs/modding/native-mods.md.

use std::sync::atomic::{AtomicI32, Ordering};

use larp_mod_api::{Args, Guid, Mod, Tone, Vector3, game, larp_mod, menu::Menu, natives as n, vk};

larp_mod!("example-native-mod", main);

/// A tulip. Model hashes are 64 bits here.
const CAR: u64 = 0x3d45_e1e6_9ec0_9232;
/// A marker's style: the one the story gives companions.
const STYLE: u32 = 0x1936_5607;
/// What CREATE_VEHICLE and CREATE_PED need in their hidden last slot: the
/// type of the box the new entity's id goes into. With 0 the game crashes later.
const ID_BOX: u64 = 0x8000_0004;

/// Our marker on the map, 0 for none: kept here so that unloading finds it.
static MARKER: AtomicI32 = AtomicI32::new(0);

fn main(m: Mod) {
    let t = m.clone();
    let mut menu = Menu::new("Example mod").key(vk::F6);
    let mut saved: Option<Vector3> = None;
    let mut car_wanted = false;
    m.on_tick(move || {
        let t = &t;
        let Some(me) = game::player_ped(t) else { return };
        menu.tick(t, |ui| {
            if ui.button("Save and mark this place")
                && let Some(at) = game::coords(t, me)
            {
                remove_marker(t);
                add_marker(t, at);
                saved = Some(at);
                ui.status("On your map now", Tone::Good);
            }
            if ui.button("Go back there") {
                match saved {
                    Some(at) => drop(game::teleport(t, me, at)),
                    None => ui.status("Save a place first", Tone::Warn),
                }
            }
            if ui.button("Make a car") {
                car_wanted = true;
            }
        });
        // A model takes some frames to load, so this asks again each tick.
        if car_wanted && make_car(t, me).is_some() {
            car_wanted = false;
        }
    });

    // Swapped for a new build, or taken out: leave no marker behind.
    let u = m.clone();
    m.on_unload(move || remove_marker(&u));

    let c = m.clone();
    m.on_command("where", move |_| match game::player_ped(&c).and_then(|p| game::coords(&c, p)) {
        Some(at) => c.reply(&format!("{:.1} {:.1} {:.1}", at.x, at.y, at.z)),
        None => c.reply("not in the world yet"),
    });
}

fn add_marker(m: &Mod, at: Vector3) {
    if let Some(r) = m.call(n::BLIP_ADD_FOR_COORDS, &Args::new().int(STYLE as i32).vector(at)) {
        MARKER.store(r.int(), Ordering::Relaxed);
    }
}

fn remove_marker(m: &Mod) {
    let mut handle = MARKER.swap(0, Ordering::Relaxed);
    if handle != 0 {
        // This one takes a pointer to the handle and clears it.
        m.call(n::REMOVE_BLIP, &Args::new().ptr(&mut handle));
    }
}

/// Asks for a car 5 m ahead of `me`; `None` while its model still loads.
fn make_car(m: &Mod, me: Guid) -> Option<()> {
    if !m.call(n::HAS_MODEL_LOADED, &Args::new().u64(CAR))?.bool() {
        m.call(n::REQUEST_MODEL, &Args::new().u64(CAR));
        return None;
    }
    let at = game::coords(m, me)?;
    let heading = game::heading(m, me)?; // radians
    let ahead = Vector3::new(at.x - heading.sin() * 5.0, at.y + heading.cos() * 5.0, at.z);
    // One struct over the slots, not separate arguments: the model, three
    // slots of flags, the place (two slots), the heading, then more flags.
    let mut args = Args::new()
        .u64(CAR)
        .u64(0)
        .u64(0)
        .u64(0xffff_ffff_0000_0000)
        .vector(ahead)
        .float(heading)
        .u64(0xffff_ffff_0001_0000);
    for _ in 8..13 {
        args = args.u64(0);
    }
    // The car comes a frame or so later, not as this call's answer: find it
    // with GET_CLOSEST_VEHICLE when you need to do more with it.
    m.call(n::CREATE_VEHICLE, &args.u64(ID_BOX)).map(|_| ())
}
