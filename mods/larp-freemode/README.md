# larp_freemode

Free roam in the world of VI under larp, without the story. The intro is cut short, no missions start, and
you're left with the player in the open world. The story's game mode also runs on the game's lighter base
content.

It's an ordinary larp mod: one DLL in larp's mods folder. Take it out and the story is back.

## What you need

- **larp with mod API version 3 or newer.** That's the version that lets mods see and refuse script starts.
  On an older larp the mod stays off and writes one line to the log:
  `larp is older than this mod's larp-mod-api; not started`.
- **The game**, set up for larp as usual.

You don't need the mod SDK to play. It's compiled into the DLL. You need it only to build the mod yourself
(see below).

## Install

1. Get `larp_freemode.dll` (a release, or build it below).
2. Copy it into larp's mods folder, making the folder if it isn't there:

   ```powershell
   New-Item -ItemType Directory -Force "$env:LOCALAPPDATA\larp\mods"
   Copy-Item larp_freemode.dll "$env:LOCALAPPDATA\larp\mods"
   ```

3. Start larp with mods on:

   ```powershell
   .\run-larp.ps1 -Mods
   ```

   (`-World` does the same.) If you start `larp.exe` yourself, set `LARP_MODS` to the mods folder first.

## What you'll see

1. The game boots as usual. At the start screen, press **A**.
2. The story loads and its opening mission starts. That mission is what sets up the player and the world,
   so it has to run for a moment.
3. About **5 seconds** later, as soon as it has set up the world, the mission is told to stop, and a notice says
   *"Free mode: the story's missions are off"*. You're standing in the world with control of the player.
4. From then on the story's attempts to start its missions are refused, so it stays free roam.

To get the story back, delete `larp_freemode.dll` from the mods folder and start again. Larp also notices the
file is gone and unloads the mod, but missions it refused this session won't come back until you restart.

## Settings

| Environment variable | Default | What it does |
|---|---|---|
| `LARP_FREEMODE_EXIT_AFTER` | `5` | Seconds the opening mission runs before it is stopped. Too short and the world may not be loaded yet. |

## Checking on it

With larp's control file on (larp-mcp, or `run-larp.ps1 -Log`), send:

- `mod freemode` shows what the mod has done: waiting, mission running (with seconds left), or free roam,
  plus how many mission starts it refused.
- `mod threads` lists the scripts running. In free roam that's only `5b5eeffe` (`story000`).

The log notes each script start and each start a mod refused (`world: script … not started: a mod refused it`).

## How it works

- The whole story is one script, `story000`, run by the game mode. It has to stay running: if it's stopped,
  the game reloads and carries on with the next story scene.
- `story000` starts each mission as a script of its own. larp passes every script start to mods first, and a
  mod can refuse it.
- The opening mission (`72e73a29`) is what switches the world on: streaming, camera and drawing. Refuse it
  outright and you get a black screen. So the mod lets it start **once**, asks it to exit after
  `LARP_FREEMODE_EXIT_AFTER` seconds, and refuses every restart. An exit isn't a pass, so the story doesn't
  move on.
- The mod also asks larp for the **bare content**: the story's game mode loads the game's three base content
  items instead of its nineteen.

## Build it yourself

From the larp source tree (it's a member of the workspace):

```powershell
.\build-larp.ps1
```

That builds larp, the example trainer and this mod. The DLL is `target\release\larp_freemode.dll`. It's not
copied into the mods folder on purpose, because it turns the story off. Copy it there when you want free
roam.

Only this mod, with the Rust toolchain from `rust-toolchain.toml`:

```powershell
cargo build --release -p larp-freemode
```

## Known limits

- The opening cutscene starts and is cut off at once: the mission has to run its first few seconds, because it sets up the player and the world.
- Only the opening mission is on the refuse list. Other missions the story might offer later (for example
  when you walk into a mission marker) aren't blocked yet. Their name hashes go in `MISSIONS` in
  `src/lib.rs`.
- It's made for the build of the game larp supports. Script and native hashes are specific to that build.
