# Races

Car races between players: a host lays out checkpoints, others join, a synced countdown starts it, every
racer sees the checkpoints on the game's own map, and the server announces the finish order. This note
says what the game offers for races, what SixM uses of it, and how a race stays the same for everyone.
Playing one is in [commands](../players/commands.md#races).

## What the game offers

The question was whether SixM can drive the game's own race system (the checkpoints, race blips,
countdown and positions its missions use) instead of building races. Findings, from the native catalogue
([reference](../../crates/larp-mod-api/natives/reference/README.md)), the title and earlier research:

| Piece | In this build | Used |
|---|---|---|
| Map markers (blips) | `BLIP_ADD_FOR_COORDS`, `BLIP_ADD_MODIFIER`, `SET_BLIP_COORDS`, `DOES_BLIP_EXIST`, `REMOVE_BLIP` and the label call `6D506409F43F5177`. Proven in play by [player blips](../../mods/sixm/src/playerblips.rs). | Yes |
| Blip looks | A style is the hash of its name: `blip_style_companion` is `19365607`, `blip_style_objective` (the place a mission sends you next) `1857A152`, read off the game's own mission blips. | `blip_style_objective` |
| GPS route | Read only: `IS_WAYPOINT_ACTIVE`, `_GET_WAYPOINT_COORDS` (used by `/tpwp`), `GET_GPS_BLIP_ROUTE_FOUND` and `_LENGTH`. Nothing named sets a waypoint or gives a blip a route; a route flag (`0x400`) was seen in a map structure, not a native. | No |
| 3D checkpoints | `_CREATE_MARKER` (`3EE3A8EDB00C611A`) and `_REMOVE_MARKER` (`AD5DE3C4D6CD6A2C`), named in the public [GTA VI hash database](https://github.com/NotHGM/gta6-hash-database). Kind [2] is the game's race checkpoint: the tall pink beam with its distance, plus its own map blip ("Checkpoint", or the flag of "Finish Line"). See [below](#the-games-race-checkpoints). (`DB107A3FA834D989` turned out to be `ADD_DECAL`.) | Yes |
| Countdown, race HUD | No named scaleform or movie natives. The title holds no race strings in the clear. | No |
| Race missions | Mission scripts are in `script.rpf`, compressed. SixM can resume the story and end a script thread, not start or drive a mission script. | No |

So the game's race pieces that SixM can call today are the map markers and the race checkpoints. The rest is not reachable yet:
it needs natives found in the title and checked in the game first (see
[native mods](../modding/native-mods.md)). The design keeps each of them behind the engine, so a later
build can swap SixM's own drawing for the game's without changing the race or the network.

## Who owns a race

The server. Races are the bundled `race` resource ([server](../../apps/sixm-server/resources/race/server.luau),
[client](../../apps/sixm-server/resources/race/client.luau)), not a core feature:

- It needs no change to the protocol: it uses the resource events every build already carries.
- A host can stop, replace or edit it like any resource, and keep its saved tracks in its `store.json`.
- Its rules can be tested without the game ([tests](../../crates/sixm-script/tests/race.rs)).

The server holds the one open race: the track, the host, the zone, the racers in join order, the state,
the start time and each racer's next checkpoint, finish place and time. Clients hold a copy to draw.

## A race, step by step

States: **lobby** (track being laid out, racers joining), **countdown**, **running**, then it closes with
the results.

1. **Track.** `/race new` makes the race. The host's `/race cp` adds their current position as the next
   point (20 m apart at least, 64 points at most); point 1 is the start line, the last the finish.
   Every change is resent to the racers (`race:track`). Saved tracks are lists of points.
2. **Grid.** Racer *n* (in join order) lines up in two columns behind the start line, facing the first
   checkpoint: 3.5 m either side, the first row 6 m back and 9 m between rows. The server works the spot
   out and sends it with the track; it is a marker, not a teleport.
3. **Countdown.** `/race start` sets the start time on the server's clock and sends every racer the
   delay (`race:countdown`). A client starts its own count from when that arrives, less half its round
   trip, so everyone sees **GO** at about the same moment, give or take how much the round trip varies. The server ignores any claim
   before its own start time, so a client's clock cannot start early.
4. **Checkpoints.** A client checks its own car against its next checkpoint every frame (12 m across,
   15 m up or down) and says so (`race:hit` with the point's number). It moves its markers on at once.
   The server accepts the claim only for that racer's next point, after the start, from the race's zone,
   and with the position the server already has for them within 60 m more than the radius (it trails a
   fast car). It answers with the racer's next point (`race:progress`); a refusal puts the client back.
5. **Positions.** Every second the server ranks the racers (finished by place, then the most
   checkpoints, then the closest to their next) and sends the table (`race:standings`).
6. **Finish.** The last checkpoint's accepted claim records the time on the server's clock from the
   start. Each finish goes to every racer (`race:finish`) as it happens. When all are in, two minutes
   after the winner, or after 30 minutes, the server sends the results and ends the race (`race:end`).

Racers who leave the server or the race's zone are out; if the host leaves before the start the race is
off. An unstarted race closes after 15 minutes.

## The game's race checkpoints

Read from the title's handlers (this build) and tried in the game with the console's `marker` command.
`_CREATE_MARKER` takes one pointer, to a typed script object, and returns an int handle. The object's
first word points at its type's table, whose word at +10h is a 64-bit type id; the fields follow. The
title reads them with aligned 16-byte loads, so the object starts 8 bytes past a 16-byte boundary. There
are five kinds; [`script_markers.rs`](../../mods/sixm/src/script_markers.rs) lists their fields.

Kind [2] (type id `E13A804E0E7E7522`) is the race checkpoint:

| Field | What it does (seen in the game) |
|---|---|
| +8 position | Where it stands. |
| +18 byte | 1: the finish (the map shows the chequered "Finish Line"). |
| +19 byte | 0: the game adds a trigger and takes the checkpoint away when the player reaches it. Races set 1, because the server decides. |
| +1A byte | 1: the beam stands in the world, with the distance on top; 0: on the map only. |
| +1C float, eight optional floats | Not needed: unset, the game's own marker settings give the look. |

Kind [0] draws a loaded model tinted by a colour hash (`color_red`, `color_objective`); kinds [1], [3]
and [5] are not tried yet. `_MODIFY_MARKER` (`F328ABEBE20D5E19`) exists; a moved checkpoint is remade
instead.

## On the client

The script draws a panel on the right (time, checkpoints, distance to the next one, standings) and the
count with notices. The markers are the game's: the script hands the host up to four marks
(`race.marks`: the next checkpoint, the one after, the finish, the grid spot) and
[the host](../../mods/sixm/src/race.rs) makes and removes them. The next checkpoint, and the finish once
it is next, are race checkpoints with the beam; the one after is a race checkpoint on the map only; the
grid spot is a blip labelled by the script. A build without the marker natives gets labelled blips for
all four. Scripts get no handles; only the `race` resource has the binding; its marks go when it stops.

## Compatibility

Nothing in `crates/larp-net` changes. Races travel as resource events over the reliable channel that
every client and server since resources have carried, under the usual event limits.

| Server | Client | Result |
|---|---|---|
| Without the resource | Any | No races. Nothing else changes. |
| With it | With `race.marks` | Full races. |
| With it | Older | The script runs; `race.marks` is missing, so no map markers. It still races, with the distance in the panel. |

## What is checked, and what is not

The tests cover a race from lobby to results, refused claims (too early, too far, out of order), the
grid, zone changes, the host leaving, saved tracks, the client's countdown with its latency allowance,
its claims and markers, and an older client; and the host's handling of markers (moving them on,
remaking a dropped one, the limit).

Checked in the game (one client on a local server, build 188, a start line and four checkpoints at the
airport): the race blips are made (`blips` in the F9 console: race marks live 2, none failed). They show
on the pause map as pink dots, labelled "Checkpoint 1" with the distance when pointed at. They draw no
GPS line by themselves. The panel, the count of 4, 3, 2, 1 and GO, the server's "Go!", accepted
checkpoints, the finish ("finished 1st in 1:01.3") and the results all worked, and the blips were gone
after it ended. The client was moved between checkpoints by teleport, not driven.

The race checkpoint was then checked on its own with the console's `marker` command: the beam stands
where it is put, with its distance, its map blip reads "Checkpoint" (or "Finish Line"), and with +19 at
0 the game took it away when the player walked in. Then a race (start line, two checkpoints, finish)
ran with them: the beam stood at checkpoint 1 through the countdown; once through it, the map showed
checkpoint 2 and the finish as "Checkpoint", then the finish flag; the finish was announced
("finished 1st in 1:26.3") and no checkpoint was left on the map. The finish beam itself was not on
screen (the camera can't be turned from automation).

Not yet checked: two clients in one race, the countdown across real latency, the minimap (it was not on
screen), and whether 60 m of slack suits fast cars. A client can still lie about reaching a checkpoint near where it is; a minimum time per stretch
(distance over a top speed) would catch a teleport.

## Next

1. In the game: two clients, driving rather than teleporting, to see the count line up and the standings
   change places.
2. A dimmer look for the one after (the +1C float, the optional floats), what the trigger does when
   left on (a sound or flash on passing), and a blip route.
3. Laps, a shared car for everyone at the grid (`spawn_car`), and a move to the grid spot on start.
