# Writing mods for larp

A mod is a DLL that larp loads alongside the title. It runs on the game thread once a frame, right after the title's
own scripts. From there it can call the title's script functions (natives), draw panels on screen, read the keyboard
and pad, and answer commands sent through larp's control file.

## Your first mod (Rust)

```toml
# Cargo.toml
[package]
name = "my-mod"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[dependencies]
larp-mod-api = { path = "<larp>/crates/larp-mod-api" }
```

```rust
// src/lib.rs
use larp_mod_api::{game, larp_mod, menu::Menu, vk, Mod, Tone};

larp_mod!("my-mod", main);

fn main(m: Mod) {
    m.log("hello");
    let mut menu = Menu::new("My mod").key(vk::F7);
    let mut god = false;
    let t = m.clone();
    m.on_tick(move || {
        menu.tick(&t, |ui| {
            if ui.button("Where am I?") {
                let at = game::player_ped(&t).and_then(|p| game::coords(&t, p));
                ui.status(format!("{:?}", at), Tone::Value);
            }
            if ui.toggle("Invincible", &mut god) {
                if let Some(p) = game::player_ped(&t) {
                    game::set_invincible(&t, p, god);
                }
            }
        });
    });
}
```

Build it with `cargo build --release`, copy `my_mod.dll` into `%LOCALAPPDATA%\larp\mods`, and start larp with
`.\run-larp.ps1 -Mods`. **Hot reload:** while the game runs, rebuild and copy the DLL again. Within about a second
larp unloads the old copy (your `on_unload` callbacks run first) and loads the new one. A notice at the bottom of the
screen says so.

`examples/native_mod` is a complete example: a menu, a map marker, a car and a command. The guide to it:
`docs/modding/native-mods.md`.

## What a mod gets

| | Rust (`Mod`) | C (`LarpModApi`) |
|---|---|---|
| Per-frame code | `on_tick(closure)` | `on_tick(fn, user)` |
| Cleanup before unload | `on_unload(closure)` | `on_unload(fn, user)` |
| Call a native | `call(hash, &Args)` → `Result4` | `invoke(hash, slots, n, out)` |
| Typed natives | `game::player_ped`, `coords`, `teleport`, `set_clock`, … | – |
| Menu | `menu::Menu` (keyboard and pad) | build rows yourself |
| Panels | `show_panel(Surface::Menu / Hud, &Panel)` | `show_panel(0/1, cols, rows, n)` |
| Notices | `notify(text, ms)` | `notify(text, ms)` |
| Keyboard | `key_pressed(vk)`, `key_down(vk)` | same |
| Pad | `pad()`, `pad_pressed(bits)`, `pad_down(bits)` | `pad(&out)`, `pad_pressed(bits)` |
| Keep input from the game | `capture_input(true)` (the menu does this) | same |
| Control-file commands | `on_command("name", closure)` + `reply` | same |
| Saved data | `data_dir()`, `store::Store` | `data_dir()` |
| Time | `tick_count()`, `seconds()` | same |
| Allow or refuse script starts (v3) | `on_script_start(\|hash\| bool)` | `on_script_start(fn, user)` |
| Story mode on the lighter base content (v3) | `bare_content(true)` | same |

Rules worth knowing:

- **Natives only run from a tick or a command.** Anywhere else, `call` returns `None`.
- **Script-start filters run inside the game's script update:** decide from the hash only; call natives from a tick.
  `mods/larp-freemode` uses both v3 calls: free roam without the story's missions.
- **Wrong arguments to a native can crash the game.** A wrong *hash* is safe: it just fails. Try a native from
  outside first (below) before using it in code.
- **Panels are cheap to resend.** Showing the panel that is already shown costs nothing, so build it every tick.
- **Threads:** if your mod starts threads, stop them in `on_unload`. Its DLL is unloaded on hot reload.
- The font is ASCII. Panels are opaque blocks drawn at the system's text scale.

## Commands (control file / `larp_command`)

The control file accepts `mod …` lines (the MCP's `larp_command` sends them). The answer goes to the run log.

```
mod help                      this list
mod list                      mods loaded, their ticks and commands
mod reload [name]             unload and load again (all, without a name)
mod natives [dump]            how many natives the image has; dump writes every hash
mod call <hash|NAME> [args]   call a native: i:5 u:7 f:1.5 b:1 h:0x1234 g:<low>,<high> v:x,y,z s:text
mod notify <text>             a notice on screen
mod diag                      what native calls depend on (script threads, run context)
mod <command> [args]          a command a mod added
press <key> [ms]              hold a key as if typed (F6, Enter, Up, A, 0x74)
```

`mod call` is the quickest way to try a native: `mod call PLAYER_PED_ID`, then
`mod call GET_ENTITY_COORDS g:<low>,<high> b:1`. The answer shows the result as an int, a float, a vector and an
entity.

## Natives

All 1,829 natives of the community GTAVI-Native-Database (MIT, RAGEngineer & Contributors) for this build come in
three forms:

- `natives::GET_ENTITY_COORDS` (or `natives::entity::GET_ENTITY_COORDS`): the hash, for `Mod::call`.
- `script::entity::get_entity_coords(&m, entity, true)`: a typed call that returns `Option<Vector3>`.
- `game::coords(&m, entity)`: hand-written, friendlier calls for the common ones.

Many parameters are still unknown in the database (`p0`, `Any`). Try a native with `mod call` before relying on it.
`mod natives` says how many named natives the running image has stubs for. `mod natives dump` writes every hash
with its name.

To update the database, replace `natives/natives.json` and run `python natives/gen.py`. That regenerates
`src/natives.rs` and `src/script.rs`; don't edit those by hand.

### The full library

- **Reference:** [`natives/reference/`](natives/reference/README.md) lists every native this build registers
  (6,817), per namespace: hash, name, signature, and whether it is ours, untested, a stub, or unnamed.
- **Any native, named or not:** `catalog::info(hash)` gives its handler, the argument slots it reads and whether
  it is a stub; `Mod::call(hash, &args)` calls it. Check `stub` before building on a network native.
- **Helpers over checked natives:** `decor` (named values on entities), `game` (player, places, world).
- **Adding a finding:** put it in `natives/ours.json` (`"tested": false` until checked in the game) and run
  `python natives/gen.py`. `natives/catalog.tsv` is the IDA survey behind the catalog.

## C and C++

`include/larp_mod.h` is the same ABI. Export `void larp_mod_main(const LarpModApi* api)`, check `api->version >= 2`
for the fields after `tick_count`, and register from there.

## Versioning

The API table only grows. A mod built against an older `larp-mod-api` runs on a newer larp. A mod built against a
newer one sees an older larp's version and stays off (the `larp_mod!` macro logs it).
