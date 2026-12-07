# larp: working notes

## Fast iteration: straight into the free-roam world

Use this loop for anything that needs the game world (natives, spawning, sixm work). It gets to a
playable world in about 2 minutes, then iterates live without relaunching.

### 1. Get into the world (one launch)

- Have `larp_freemode.dll` in `%LOCALAPPDATA%\larp\mods` (build: `cargo build --release -p larp-freemode`).
- Start: `Start-Process powershell -ArgumentList '-NoProfile','-File','C:\Users\traid\Documents\src\src\run-larp.ps1','-Mods','-Log' -WindowStyle Minimized`.
- Wait for `pipelines: every queued one is made` (shaders, ~30-60 s), then `pad a 300` at the start
  screen (keyboard `press a` needs the window's focus and often misses). Send it once and wait for
  free roam: a run with extra `press a`s and commands sent during the loading screens stayed on the
  loading screen for good (2026-12-07).
- Give no mod commands until `mod call IS_SCREEN_FADED_IN` is true (~20 s after free roam).
- Free roam is up at `[freemode] the opening mission asked to exit ... free roam` (~35 s after A). The
  freemode mod has then ended the opening mission, refuses missions, and hides the first mission's marker.
- Only the story thread (`5b5eeffe`, `story000`) runs; `mod threads` shows it.

### 2. Iterate live: don't relaunch

- **Mods hot-reload.** Copy a rebuilt mod DLL into the mods folder and larp reloads it within seconds,
  and so does deleting it. Put experiments in a mod, not in larp: a larp change means a relaunch.
- **`mods/larp-probe`** is the live reverse-engineering mod (not shipped). Copy
  `target\release\larp_probe.dll` into the mods folder, then:
  - `mod probe base <hex>`: the title's base this run, from the log line `mapped at 0x...`. Set it again
    after every reload of the probe.
  - `mod probe call <rva> [ints]`: calls title+rva under the native lock.
  - `mod probe read <addr|+rva> [n]` / `mod probe write <addr|+rva> <hex bytes>`.
  - `mod probe blips`: every blip in the engine's blip store (handle, record, coords).
  - `mod probe pool <thread> <type> <id>`: removes an object from a script thread's object pool.
  - `mod probe hook` / `mod probe adds`: a live hook on the blip store's add, with call stacks. Unloading
    the probe puts the hooked bytes back; never swap it while a hook is set and the unhook failed.
  - `mod probe models [kind]`: the title's model store by kind (5 vehicles, 6 peds and animals), with
    64-bit model hashes to spawn.
  - `mod probe ncall <thread> <rva> [slots]` / `ncallas <thread> <as-id> <rva> [slots]` call a native's
    handler on a thread (as another script id); `arena <n|own>` picks the arena; `out` shows a buffer that
    a slot of 0xFEEDF00D points to.
  - Nothing in the probe is guarded: a bad address crashes the game. That's fine: relaunch and go on.
- **`mod call <NAME|hash> [i: u: f: b: h: g: v: s:]`** calls any native live. Integers are decimal
  (`i:2306`, not `i:0x902`). A 64-bit model hash is `u:0x...` (`h:` keeps 32 bits). A guid is
  `g:<low>,<high>`, where `mod pos` and the like print it high:low.
- **Natives in this build** (more in `crates/larp-mod-api/natives/ours.json`; regenerate with
  `python crates/larp-mod-api/natives/gen.py`):
  - Headings are **radians**.
  - Model hashes are 64-bit.
  - CREATE_PED and CREATE_VEHICLE are asynchronous: find the entity after with GET_CLOSEST_PED or
    GET_CLOSEST_VEHICLE.
  - Many natives take one packed struct over the slots: see `mods/sixm/src/world.rs`.
- **How larp calls mod natives** (`apps/larp/src/mods.rs`, `CurrentThread`):
  - Each call gets larp's own run context. Its thread is the story's (a class that may own entities),
    it holds a one-frame stack, and it runs in arena 2.
  - Never touch a title thread's own context or id: script threads run on job workers in parallel. A
    frame pushed on a real thread's context was run by a worker and crashed at title+0x3DE53A8.
- **`pad` holds return at once.** Wait out the hold before the next one (e.g. `larp_wait_for` with a
  timeout), or the holds overlap. `pad rt=1` drives, `lt=1` brakes, and `rx` turns the camera.
- **sixm** (`mods/sixm/README.md`):
  - Start `target
elease\sixm-server.exe`, then `mod sixm connect 127.0.0.1` in the game.
  - `sixm-server bot 127.0.0.1 --walk` or `--path <csv> [--model <hex>]` adds a fake player.
  - `mod sixm puppets` shows tracking; `mod sixm record <name>` records a path.
- **Native hook** (needs a launch with `LARP_SCRIPT_HOOK=1`, or `LARP_SCRIPT_TRACE` / `LARP_SCRIPT_BLOCK`):
  `mod block <hash>` / `mod unblock <hash>` turn a native off or on for every script, live; blocked
  calls are logged with their arguments. `LARP_BLIP_TRACE=1` logs every script-object pool add with its
  stack.
- Find what a native does with headless IDA (the idalib query server on a copy of the `.i64`), then try
  it in the running game with `mod call` or the probe. Keep the game live and keep iterating until it
  crashes.

### 3. Looking at the game

- `larp_screenshot` captures the 3D frame and the pause menus. The HUD and minimap are sometimes
  missing (they appeared while in a car).
- After A at the start screen, wait ~10 s before spawning: spawns while the screen is faded out once left it
  black. sixm waits for IS_SCREEN_FADED_IN.
- Pause map: `press escape 200`, wait ~2 s, `press enter 200`, wait ~3 s, then screenshot.
- `press w 1500` walks; the game shows an idle camera (letterbox) if the player stands still a while.
- Keys only reach the game while its window has focus. If `mod pos` doesn't change after `press w`, ask
  the user to click into the game.

### 4. Shared machine

- The GPU is shared with other sessions: take a line in `C:\thetitle\gpu-run.lock` before a run, remove
  only your own line after, and message the peer session for turns.
- No builds of `larp` during someone else's run. Mod-only builds (`-p larp-probe`, `-p larp-freemode`) are
  small, but ask if a peer has asked for a quiet machine.
- Close the game when done.
