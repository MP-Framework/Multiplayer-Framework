//! A sample mod: a roleplay helper with a menu, a HUD, saved places and
//! control-file commands.
//!
//! In the game: F6 (or pad RB + d-pad left) opens the menu; F5 shows or
//! hides the HUD (position, heading, health, time of day).
//!
//! From larp's control file (`larp_command`, `mod <name> <args>`):
//!
//! - `mod pos`: where the player is;
//! - `mod tp <x> <y> <z>`: moves the player there;
//! - `mod time <hour> [minute]`: sets the clock;
//! - `mod save <name>` / `mod goto <name>` / `mod places`: saved places,
//!   kept in the mod's data folder across runs;
//! - `mod menu`: opens or closes the menu (for testing without a keyboard).
//!
//! Every native it calls takes plain values or the player's entity; on load
//! it checks that each one's hash has a stub in the image.

use std::sync::{Arc, Mutex};

use larp_mod_api::game;
use larp_mod_api::menu::Menu;
use larp_mod_api::natives as n;
use larp_mod_api::store::Store;
use larp_mod_api::{Mod, Panel, Surface, Tone, Vector3, larp_mod, vk};

/// What the menu, the HUD and the commands share.
struct State {
    menu: Menu,
    hud: bool,
    invincible: bool,
    hour: i32,
    places: Store,
    /// Asked from a command: open or close the menu at the next tick.
    toggle_menu: bool,
}

larp_mod!("trainer", main);

fn main(m: Mod) {
    let used = [
        ("PLAYER_PED_ID", n::PLAYER_PED_ID),
        ("GET_ENTITY_COORDS", n::GET_ENTITY_COORDS),
        ("GET_ENTITY_HEADING", n::GET_ENTITY_HEADING),
        ("GET_ENTITY_HEALTH", n::GET_ENTITY_HEALTH),
        ("SET_ENTITY_COORDS", n::SET_ENTITY_COORDS),
        ("GET_CLOCK_HOURS", n::GET_CLOCK_HOURS),
        ("GET_CLOCK_MINUTES", n::GET_CLOCK_MINUTES),
        ("SET_CLOCK_TIME", n::SET_CLOCK_TIME),
        ("SET_ENTITY_INVINCIBLE", n::SET_ENTITY_INVINCIBLE),
    ];
    let missing: Vec<&str> = used.iter().filter(|(_, h)| !m.native_exists(*h)).map(|(name, _)| *name).collect();
    if !missing.is_empty() {
        m.log(&format!("not in this build: {}; off", missing.join(", ")));
        return;
    }
    let state = Arc::new(Mutex::new(State {
        menu: Menu::new("Roleplay").key(vk::F6),
        hud: false,
        invincible: false,
        hour: 12,
        places: Store::open(&m, "places"),
        toggle_menu: false,
    }));
    m.log(&format!("loaded: F6 menu, F5 HUD; {} saved places", state.lock().unwrap().places.iter().count()));

    commands(&m, &state);

    let (tm, ts) = (m.clone(), state.clone());
    m.on_tick(move || {
        let mut s = ts.lock().unwrap();
        tick(&tm, &mut s);
    });

    let (um, us) = (m.clone(), state);
    m.on_unload(move || {
        let mut s = us.lock().unwrap();
        let _ = s.places.save();
        s.menu.set_open(&um, false);
        um.hide_panel(Surface::Hud);
    });
}

fn tick(m: &Mod, s: &mut State) {
    if std::mem::take(&mut s.toggle_menu) {
        let open = !s.menu.is_open();
        s.menu.set_open(m, open);
    }
    if m.key_pressed(vk::F5) {
        s.hud = !s.hud;
        if !s.hud {
            m.hide_panel(Surface::Hud);
        }
        m.notify(if s.hud { "HUD on (F5)" } else { "HUD off (F5)" }, 1500);
    }
    if s.hud {
        hud(m);
    }
    // The menu borrows the rest of the state.
    let State { menu, hud, invincible, hour, places, .. } = s;
    menu.tick(m, |ui| {
        let player = game::player_ped(m);
        ui.submenu("Player", |ui| match player {
            None => ui.info("No player yet", ""),
            Some(p) => {
                let at = game::coords(m, p).unwrap_or_default();
                ui.info("Position", format!("{:.0} {:.0} {:.0}", at.x, at.y, at.z));
                ui.info("Health", game::health(m, p).map_or("?".into(), |h| h.to_string()));
                if ui.toggle("Invincible", invincible) {
                    let done = game::set_invincible(m, p, *invincible).is_some();
                    ui.status(if done { "applied" } else { "not applied" }, if done { Tone::Good } else { Tone::RED });
                }
            }
        });
        ui.submenu("Places", |ui| {
            if ui.button("Save here") {
                match player.and_then(|p| game::coords(m, p)) {
                    Some(at) => {
                        let name = format!("place {}", places.keys_with("place.").len() + 1);
                        places.set_vector(&format!("place.{name}"), at);
                        let _ = places.save();
                        ui.status(format!("saved as {name}"), Tone::Good);
                    }
                    None => ui.status("no player yet", Tone::RED),
                }
            }
            ui.separator();
            let keys = places.keys_with("place.");
            if keys.is_empty() {
                ui.info("None saved yet", "");
            }
            for key in keys {
                let name = key.trim_start_matches("place.");
                if ui.button(name)
                    && let (Some(p), Some(to)) = (player, places.get_vector(&key))
                {
                    let done = game::teleport(m, p, to).is_some();
                    ui.status(if done { format!("went to {name}") } else { "not moved".into() }, Tone::Good);
                }
            }
        });
        ui.submenu("World", |ui| {
            if let Some((h, min)) = game::clock(m) {
                ui.info("Time now", format!("{h:02}:{min:02}"));
            }
            ui.number("Hour", hour, 0, 23, 1);
            if ui.button_with("Set the clock", format!("{hour:02}:00")) {
                let done = game::set_clock(m, *hour, 0).is_some();
                ui.status(if done { "clock set" } else { "not set" }, Tone::Good);
            }
        });
        ui.separator();
        ui.toggle("HUD (F5)", hud);
        if ui.button("Close") {
            ui.close();
        }
    });
    if !s.hud {
        // The menu's HUD toggle turned it off.
        m.hide_panel(Surface::Hud);
    }
}

/// The readouts in the top right corner.
fn hud(m: &Mod) {
    let mut p = Panel::new(26);
    p.title("Roleplay");
    match game::player_ped(m) {
        None => {
            p.text("no player yet", Tone::Dim);
        }
        Some(ped) => {
            let at = game::coords(m, ped).unwrap_or_default();
            p.pair("X", format!("{:.1}", at.x), Tone::Value);
            p.pair("Y", format!("{:.1}", at.y), Tone::Value);
            p.pair("Z", format!("{:.1}", at.z), Tone::Value);
            p.pair("Heading", format!("{:.0}", game::heading(m, ped).unwrap_or(0.0)), Tone::Value);
            let health = game::health(m, ped).unwrap_or(0);
            // Health runs 0 to 200 for the player in RAGE titles; shown as a share of that.
            let fill = health as f32 / 200.0;
            let colour = if fill > 0.5 { (110, 200, 120) } else if fill > 0.25 { (220, 180, 90) } else { (230, 90, 90) };
            p.meter(format!("Health {health}"), fill, colour);
        }
    }
    if let Some((h, min)) = game::clock(m) {
        p.pair("Time", format!("{h:02}:{min:02}"), Tone::Accent);
    }
    m.show_panel(Surface::Hud, &p);
}

fn commands(m: &Mod, state: &Arc<Mutex<State>>) {
    let c = m.clone();
    m.on_command("pos", move |_| match game::player_ped(&c) {
        None => c.reply("no player yet"),
        Some(p) => {
            let at = game::coords(&c, p).unwrap_or_default();
            let heading = game::heading(&c, p).unwrap_or(f32::NAN);
            let health = game::health(&c, p).unwrap_or(-1);
            c.reply(&format!("player {p} at {at} heading {heading:.0}, health {health}"));
        }
    });

    let c = m.clone();
    m.on_command("tp", move |args| {
        let v: Vec<f32> = args.split_whitespace().filter_map(|w| w.parse().ok()).collect();
        let [x, y, z] = v[..] else { return c.reply("tp <x> <y> <z>") };
        match game::player_ped(&c) {
            None => c.reply("no player yet"),
            Some(p) => {
                let to = Vector3::new(x, y, z);
                let done = game::teleport(&c, p, to).is_some();
                c.reply(&if done { format!("moved to {to}") } else { "not moved".into() });
            }
        }
    });

    let c = m.clone();
    m.on_command("time", move |args| {
        let v: Vec<i32> = args.split_whitespace().filter_map(|w| w.parse().ok()).collect();
        let (h, min) = match v[..] {
            [h] => (h, 0),
            [h, min, ..] => (h, min),
            _ => return c.reply("time <hour> [minute]"),
        };
        let done = game::set_clock(&c, h.rem_euclid(24), min.rem_euclid(60)).is_some();
        let now = game::clock(&c).map_or("?".into(), |(h, m)| format!("{h:02}:{m:02}"));
        c.reply(&format!("{}; the clock reads {now}", if done { "set" } else { "not set" }));
    });

    let (c, s) = (m.clone(), state.clone());
    m.on_command("save", move |args| {
        let name = args.trim();
        if name.is_empty() {
            return c.reply("save <name>");
        }
        let Some(at) = game::player_ped(&c).and_then(|p| game::coords(&c, p)) else { return c.reply("no player yet") };
        let mut s = s.lock().unwrap();
        s.places.set_vector(&format!("place.{name}"), at);
        let saved = s.places.save();
        c.reply(&format!("saved {name} at {at}{}", if saved.is_ok() { "" } else { " (not written to disk)" }));
    });

    let (c, s) = (m.clone(), state.clone());
    m.on_command("goto", move |args| {
        let to = s.lock().unwrap().places.get_vector(&format!("place.{}", args.trim()));
        let Some(to) = to else { return c.reply(&format!("no place `{}` (mod places)", args.trim())) };
        match game::player_ped(&c) {
            None => c.reply("no player yet"),
            Some(p) => {
                let done = game::teleport(&c, p, to).is_some();
                c.reply(&if done { format!("went to {} {to}", args.trim()) } else { "not moved".into() });
            }
        }
    });

    let (c, s) = (m.clone(), state.clone());
    m.on_command("places", move |_| {
        let s = s.lock().unwrap();
        let all = s.places.keys_with("place.");
        for k in &all {
            c.reply(&format!("{} {}", k.trim_start_matches("place."), s.places.get_vector(k).unwrap_or_default()));
        }
        c.reply(&format!("{} places", all.len()));
    });

    let (c, s) = (m.clone(), state.clone());
    m.on_command("menu", move |_| {
        let mut s = s.lock().unwrap();
        s.toggle_menu = true;
        c.reply(if s.menu.is_open() { "closing the menu" } else { "opening the menu" });
    });
}
