# sixm

Multiplayer for **larp**, as a mod: players join servers, see each other,
drive and fight together. Each server's game is made of **resources**,
Luau scripts the server sends its players (chat is one), so anyone can host
a server and make their own game modes.

| | |
|---|---|
| `mods/sixm` | the mod, `sixm.dll`, loaded by larp |
| `apps/sixm-server` | the server, `sixm-server.exe`, and its default resources |
| `crates/larp-net` | the network protocol (QUIC), shared by both |
| `crates/sixm-script` | the Luau sandbox resources run in |
| `crates/larp-mod-api` | the API larp gives mods |
| `apps/sixm-list` | the server list website |

## Download

From [Releases](../../releases):
- `sixm-standalone-p<N>.zip`: for players on an unmodified LarpCity
  (experimental). Copy its `mods` folder into your Larp folder.
- `sixm-mod-p<N>.zip` and `larp-freemode-p<N>.zip`: for players whose larp
  loads mods. Both DLLs go in larp's mods folder.
- `sixm-server-p<N>.zip`: everything to host a server. Read `HOSTING.md` inside.

`p<N>` is the protocol: a game and a server must have the same one.

sixm needs larp to run. larp, the free roam mod and the standalone loader's
source aren't part of this repository.

## Updates

The mod updates itself: when it loads, and every ten minutes after, it asks
the latest release for a newer `sixm.dll`. Only a build signed with the
release key, and newer than yours, is taken. If you're in a server it waits:
type `update now` in the F8 console (or leave), and it reloads without a
restart. A file `no-update.txt` in `%LOCALAPPDATA%\larp\mods-data\sixm` turns
this off. The loader, the free roam mod and the server don't update themselves.

## In the game

**The server browser** opens when you get into the game and are in no server:
**Up/Down** choose, **Enter** joins, **R** refreshes, **Esc** closes, and **F7**
brings it back (controller: d-pad, A, X, B, and RB + d-pad up). A file
`no-browser.txt` in `%LOCALAPPDATA%\larp\mods-data\sixm` stops it opening by itself.

**F8** opens sixm's console: `servers` lists servers, `join 1` joins one,
`name <name>` sets your name, `outfit` lists what you wear, `help` shows the
rest. **T** opens the chat: `/players` lists everyone with their ids, `/tp <name or #id>` takes you beside a player (a far one takes about 15 seconds: up, across, then down, so the game is not overloaded),
`/car` puts a car in front of you
(`/dv` removes it), and `/me`, `/l` (near), `/w` (whisper), `/r` and `/help`
work too.

## Zones

`/zone 2` in chat moves you to zone 2, a separate copy of the world on the same
server: you see only the players, cars and people there. `/zone 0` goes back.
Server scripts can move players with `set_zone(id, n)`.

With the default `chat` resource, players in story mode are put in zone 1 when
they connect and stay there; free roam players cannot go into it.

A listed server can show both: `story = true` under `[list]` in `server.toml`
(or `--list-story`) lists it twice, "(free roam)" and "(story mode)", each with
its own player count. Joining the story entry does not switch your game: turn
story mode on first (below).

## Story mode

Free roam is the default. To keep your own story going while you play, type
`story on` in the F8 console and restart the game (`story off` and a restart
go back). It needs the free roam mod from the same release or newer. In a
server your game then keeps its own time, weather, police and pedestrians,
and handles your death itself; missions aren't shared, and other players
aren't hidden in cutscenes.

## What is shared

The game has no netcode of its own here, so sixm carries each thing across
itself. Shared now:

- **Players:** walking, running, sprinting, jumping, health, character model
  and clothes.
- **Vehicles:** driving and passengers, the driver's doors and engine, and
  cars spawned as shared objects. Other players' cars are pushed along, so
  their wheels don't steer.
- **Fighting:** fists, held weapons and gunfire, running people over (the
  game's own hit detection, applied in the victim's game), deaths and respawns.
- **World:** time, weather, and pedestrians on foot (players near each other
  see the same ones).
- **Server:** chat and resources.

A player whose updates stop (usually because they are over 400 m away) is not
shown until they resume.

Not shared yet: traffic and police (each game has its own), car damage, shoves
and cars ramming cars, loose objects, explosions and fires, clothing colours,
horn, siren and lights, and your own crouch.

## Host a server

Unzip `sixm-server-p<N>.zip`, look over `server.toml`, run `start.bat`.
[`apps/sixm-server/HOSTING.md`](apps/sixm-server/HOSTING.md) covers ports,
tunnels, the server list and admins.

## Make resources

[`apps/sixm-server/resources/README.md`](apps/sixm-server/resources/README.md)
describes every function scripts have, on the server and in the game. Start
from a copy of `resources/chat`.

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
(MIT, its licence beside it).
