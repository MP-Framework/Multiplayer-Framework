# sixm

Multiplayer for **larp**, as a mod: players join servers, see each other,
drive and fight together. Each server's game is made of **resources**,
Luau scripts the server sends its players (chat is one), so anyone can host
a server and make their own game modes.

**Community:** join us on Fluxer at **https://fluxer.gg/z3CLmZFE** for help, bug reports,
servers to play on and news of new builds.

| | |
|---|---|
| `mods/sixm` | the mod, `sixm.dll`, loaded by larp |
| `apps/sixm-server` | the server, `sixm-server.exe`, and its default resources |
| `crates/larp-net` | the network protocol (QUIC), shared by both |
| `crates/sixm-script` | the Luau sandbox resources run in |
| `crates/larp-mod-api` | the API larp gives mods |
| `apps/sixm-list` | the server list website |

## Download

**Players: download [sixm-mod-p11.zip](https://github.com/traidy2222/sixm/releases/latest/download/sixm-mod-p11.zip). One ZIP includes both required DLLs.**

1. Close the game.
2. Extract the ZIP and copy **both** `sixm.dll` and `sixm_host.dll` directly
   into your Larp runner's mods folder (typically `bin/mods`).
3. Start Larp with mods enabled.

No branch selection or separate Neo bridge download is needed. The browser
helper is included in `sixm.dll`. Keep one active host copy; an older copy in
another scanned mods folder can hide the new one.

Server hosts use `sixm-server-p<N>.zip` from [Releases](../../releases)
and follow the included `HOSTING.md`.

The bundled host targets Larp-derived Windows runners with native DLL loading
and the supported title-image/TLS format. Complete existing SixM API hosts can
initialize the client themselves. Startup loading is checked on stock Larp
1.3.0 and Neo Test 5; gameplay and NUI on those stock ports remain unverified.
Ports without those loader facilities need additional integration. Both client
and host source are maintained together on `main`.

`p<N>` is the protocol: a game and a server must have the same one.

sixm needs larp to run; larp isn't part of this repository.

## What the server hears when a game ends

When the game ends, the client tells the server it was in: either that the game was closed, or the
number Windows calls its exit code when it crashed. If there was no time to say so, the next join
says whether the last session was closed, crashed, was ended from outside or lost its connection,
and how many minutes ago it began. These are words and numbers from a fixed list: no names, places,
files or log text. `mod sixm reports off` keeps crashes and the last session to yourself; closing
the game is still an ordinary goodbye.

After a crash, the next server you join also hears where in the code it was: the exception's number,
which module it was in and how far into that module, and the same for up to 16 calls that led there.
A module is said by a word from a fixed list: the game, the program that runs it, sixm and other mods
we know, Windows and DirectX, the graphics driver, upscalers and frame generation (DLSS, FSR, XeSS),
and overlays and recorders (Steam, Discord, OBS, Medal and the like). One that is not on the list is
only "other". So the server can learn that you use one of these programs, but only when the crash was
in it or went through it. If the game was reading or writing next to
address zero, that small number too, and whether sixm was at work at the time. These are places in
code, the same on every PC. No names, files, memory contents or real addresses, and nothing about
you. It is kept in `crash-place.txt` next to sixm's settings until it is sent.
`mod sixm reports off` stops it and empties that file.

## Optional fatal crash metadata

Fatal reporting is off by default. While connected to the server you want to report to, enter
`mod sixm reports fatal on` in the console. This allows future qualifying terminal errors only.
On a later join to that same configured server, the client can send a bounded metadata record:
a per-consent report identifier, UTC time and its basis, an exception code, a recognized module
and its relative offset (if available), and the reporting client's build. The server does not
receive the raw log, register dump, absolute address, player identity from the fault, or
preceding gameplay. The reporting connection does not prove which server was involved in the fault.

Use `mod sixm reports fatal off` to revoke this opt-in. `mod sixm reports off` also disables it;
turning ordinary reports back on does not opt you in again. Hosts must install the matching
`resources/crash` resource to receive and acknowledge fatal metadata. Older p11 servers remain
playable but do not acknowledge the new report. The updated resource drops legacy free-text
submissions rather than writing them into the server log.

## Local spawn diagnostics

SixM records when it dispatches a ped, clone, or vehicle creation call and when
the call returns. On Windows the last two 64 KiB logs are under
`%LOCALAPPDATA%\larp\logs` as `sixm-spawn.log` and `sixm-spawn-prev.log`.
The logs carry categories, times, a local process and request number, the client
build, and dispatch results. They contain no entity, model, player, or location
data, and nothing from these files is uploaded. A returned call does not prove
the asynchronous spawn completed; a missing return is only a lead.

## What is shared

The game has no netcode of its own here, so sixm carries each thing across
itself. Shared now: players moving, jumping and driving (cars are pushed
along, so their wheels don't steer); fist fights, shooting and running people
over (the game's own hit detection, applied in the victim's game); deaths and
respawns; the time and weather; cars spawned as shared objects; chat and
server resources.

Not shared yet: traffic, pedestrians and police (each game has its own), car
damage, shoves and cars ramming cars, loose objects, explosions and fires.

## Host a server

Unzip `sixm-server-p<N>.zip`, run `start.bat` and say who may join: home,
friends or everyone. You need no tunnel and no router settings: games are led
to your server and connect to it directly.
[`apps/sixm-server/HOSTING.md`](apps/sixm-server/HOSTING.md) covers ports,
tunnels, the server list and admins.

## Make mods

Start with the [modding guide](docs/modding/README.md): your first resource,
[porting a FiveM script](docs/modding/fivem.md), and
[native mods](docs/modding/native-mods.md) that call the game's own functions.
Every function scripts have is in the
[script reference](apps/sixm-server/resources/README.md).

## Build

Windows, with Rust (the version in `rust-toolchain.toml`) and the Visual
Studio C++ build tools:

```
cargo build --release -p sixm-server -p sixm
cargo test -p larp-net -p sixm-script -p sixm-server -p sixm
```

## Licence

GPL-3.0-or-later (`LICENSE`). The natives list in
`crates/larp-mod-api/natives` comes from the community GTAVI-Native-Database
(MIT, its licence beside it). Pages can use jQuery
3.6.0 (`crates/sixm-nui-host/src/jquery-3.6.0.min.js`, MIT, its notice in the file).
Some of sixm is ported from GotTwoApples
(https://github.com/TideOPL/GotTwoApples) by TideOPL (GPL-3.0-or-later),
among it the Docker files, the server list's limits, how the interface finds
the presents and the command queue of a game already running and the
brightness it draws at on HDR back buffers (`crates/sixm-egui`), and keeping
key messages from the game's window procedure while sixm holds the input
(`mods/sixm/src/game_input.rs`). Such code names its source in its file's
header; for the Docker files, the Dockerfile's.
The interface drawn into the game's frames (`crates/sixm-egui`) uses egui
(MIT or Apache-2.0) with its bundled fonts (their licences are in the egui
crate).

## Launcher development

The optional launcher is built with `tools/build_launcher.ps1`; its packaging
and configuration guide is in `apps/sixm-launcher/README.txt`. Players only
need the mod ZIP linked above.
