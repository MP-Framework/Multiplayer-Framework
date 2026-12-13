# Races

Car races between players. An admin defines a race once (track, car, time, weather) and the server keeps
it. Its start is on everyone's map; whoever goes there opens it, the chat calls the others, and the
racers race in their own copy of the world, in the race's car, time and weather, through the game's own
checkpoint beams, while the server announces the finish order. This note says what the game offers for
races, what SixM uses of it, and how a race stays the same for everyone. Playing one is in
[commands](../players/commands.md#races).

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
- A host can stop, replace or edit it like any resource. Saved races live in its `store.json` (`races`,
  and `tracks` from the first version), so they outlast restarts.
- Its rules can be tested without the game ([tests](../../crates/sixm-script/tests/race.rs)).

The server holds the saved races, each admin's draft, and the one race being run: its definition, who
opened it, its zone, the racers in join order with where each came from, the state, the start time and
each racer's next checkpoint, finish place and time. Clients hold a copy to draw.

## A race, step by step

States: **lobby** (racers joining), **countdown**, **running**, then it closes with the results.

1. **Definition.** Only admins (`is_admin`) define races: `/race new <name>` starts a draft, `/race cp`
   adds the admin's position as the next point (20 m apart at least, 64 points at most; point 1 is the
   start line, the last the finish), `/race car`, `/race time` and `/race weather` set the rest, and
   `/race save` stores it. Up to 16 races; every change of the list goes to every player (`race:starts`:
   each start line, and the race now taking racers), as does the list on joining. While a definition is
   open, the admin's game is told its name and count (`race:draft`, nil once saved) and shows them; E
   (or D-pad left) there sends `race:cp`, which the server takes as `/race cp` at the admin's position on the
   server, from admins with an open definition only.
2. **Opening.** At a start line a client shows "Press E to start it" (within 8 m). E sends `race:open`;
   the server checks the sender is within 70 m of that start by its own position (10 m and the usual
   60 m of slack), that no other race is on, and opens it. It tells everyone in chat, and again 15 s
   before the count. Pressing E at the open race's start, or `/race join` anywhere, joins it.
3. **Joining.** The server notes the racer's zone and moves them to the race's own (`0x52430000` plus the
   race's number): to the network that is leaving one copy of the world for another, so the players not
   in the race, and their cars and traffic, go from the racer's game. The racer gets the track, their
   grid spot and the race's world (`race:track`). The client moves 3 m beside the grid spot once, and
   holds the race's time (clock stopped), weather and no traffic through `race.world`, for that game only.
   No traffic means the game makes none, and the host takes away the game's own vehicles (traffic,
   parked cars, the airport's planes) within 300 m of the racer, up to eight a second. It keeps the last
   car the player sat in that is not shared (their own, left at the start): their own cars read the
   same population types as the game's, so the type alone does not tell them apart.
4. **Grid and car.** There is one grid spot, 6 m behind the start line and facing the first checkpoint,
   and every racer's car is made on it. Once the server has the racer within 20 m of it, it makes the
   race's car there, facing up the track (`spawn_car` with `handoff` and `at`), held by the resource, and
   tells the racer which object it is (`race:car`). Their game puts them in the driver's seat
   (`race.seat`) and starts the engine; until GO, a racer who gets out is put back in it where it is.
   The car is held still until GO (`race.hold`), so nobody jumps the start. From joining until 10 s
   after GO the other racers' cars are ghosts to theirs (`race.ghost`): they pass through it. After
   that each pair turns solid once the two cars are 6 m apart, so nobody is made solid inside another
   car.
5. **Countdown.** 60 s after opening (or at `/race start` by whoever opened it, or an admin) the server
   sets the start time on its clock and sends every racer the delay (`race:countdown`). A client starts
   its own count from when that arrives, less half its round trip, so everyone sees **GO** at about the
   same moment, give or take how much the round trip varies. The server ignores any claim before its own
   start time, so a client's clock cannot start early.
6. **Checkpoints.** A client checks its own car against its next checkpoint every frame (12 m across,
   15 m up or down) and says so (`race:hit` with the point's number). It moves its markers on at once.
   The server accepts the claim only for that racer's next point, after the start, from the race's zone,
   and with the position the server already has for them within 60 m more than the radius (it trails a
   fast car). Once the server has seen the racer drive the race's car, it also refuses a claim made out
   of it (on foot, a passenger, or in another car). It answers with the racer's next point
   (`race:progress`); a refusal puts the client back.
7. **Resets.** From GO the client gives its host the place a racer goes back to (`race.respawn`): the
   last checkpoint the server has accepted, facing the next one, or the grid before the first. A racer
   who gets out of the race's car (stuck, upside down, or past a checkpoint they missed) is put back
   there at once, in the car, repaired (`SET_VEHICLE_FIXED`), still and on its wheels, with the engine
   running; for 3 s the other cars are ghosts to it, so nobody lands inside another car. A car past
   repair (or gone) leaves the racer there on foot: the client says so (`race:wrecked`), and once the
   server has them within 20 m of that point it makes a new car there (`race:car`), at most one every
   5 s.
8. **Watching.** While the race runs the server checks each racer every 250 ms against the position it
   already has for them. A move of more than 130 m a second plus 40 m (no race car is that fast: a
   teleport) is sent back (`race:back` with the next point; the client resets at once), unless it lands
   within 30 m of the grid or a checkpoint already passed, where a reset puts racers. So is a racer out
   of the race's car, or in another, for 3 s, once the server has seen them in theirs: the check needs
   the shared car a player is in, which only clients that say so give (`car` in the player record).
   The server's log names whoever it sends back, and why. The checks rest for 3 s after a send-back.
9. **Positions.** Every second the server ranks the racers (finished by place, then the most
   checkpoints, then the closest to their next) and sends the table (`race:standings`).
10. **Finish.** The last checkpoint's accepted claim records the time on the server's clock from the
   start. Each finish goes to every racer (`race:finish`) as it happens. When all are in, two minutes
   after the winner, or after 30 minutes, the results go to the chat and the race ends (`race:end`).
11. **Home.** A racer who leaves the race, or is in it when it ends, loses the race's car and goes back to
   the zone they came from, and the client gives the world back to the server. One who leaves the
   server mid-race is put back in their zone when they return (by key).

Racers who leave the server or the race's zone are out; the race goes on while anyone is in it.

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

Kind [0] reads a model name and a colour hash (`color_red`, `color_objective`), which is how the game
could draw a street race's pink direction chevrons. In the game it refused every name tried: its
defaults, `tulip`, and the older games' marker models `prop_mk_race_chevron_01`, `prop_mk_arrow_3d` and
`prop_mk_cylinder`. Something else must be loaded or set first: its handler needs reading. Kinds [1],
[3] and [5] are not tried yet. `_MODIFY_MARKER` (`F328ABEBE20D5E19`) exists; a moved checkpoint is remade
instead.

## On the client

The script draws a panel on the right (time, checkpoints, distance to the next one, standings) and the
count with notices. The markers are the game's: the script hands the host up to 20 marks
(`race.marks`: the next checkpoint, every one after it, the grid spot) and
[the host](../../mods/sixm/src/race.rs) makes and removes them. Only the next checkpoint (the finish, once
it is next) is one of the game's race checkpoints, so only it stands as a beam; the ones after it and the
grid spot are blips labelled by the script ("Checkpoint 3", "Finish"). The game draws a beam for every
race checkpoint it makes, so a host without `race.seat` (which drew the one after as a race checkpoint
too) is sent only the next one and the one after. A build without the marker natives gets labelled blips
for all of them. Scripts get no handles; only the `race` resource has the bindings; its marks, seat,
hold and ghosts go when it stops.

A track's points are where a player stood or drove, about a metre up, so a beam made there floated. The
host looks for the ground under each beam (`GET_GROUND_Z_AND_NORMAL_FOR_3D_COORD`, from a metre above
the point, accepted only up to 5 m below it) twice a second until it finds it, and makes the beam there
(the game's race checkpoints cannot be moved, so it is made again). Ground not loaded yet (the game
reads 0 or nothing) leaves the beam where it was given until it is.

The ghosts are this game's alone: each frame `SET_ENTITY_NO_COLLISION_ENTITY` both ways between the
race's car (or the car the player is in) and every other shared car here, which in the race's own part
of the world are the racers'. The native keeps a list of pairs on the first car, each with a mode (twice
the last argument, see [contacts](../vehicle-engine/04-contacts.md)). With false the pair passes through
until it is changed; to let it go the host asks for the pair again with true, and from then the cars hit
each other again. Asked with true alone, they hit each other from the start. Each racer's game does the
same for their own car, so a pair passes through on both sides. The `blips` report gives the closest
another shared car came to ours since the ghosts were let go: about 2 m or more when they hit each
other, near nothing when one passes through. The host
also sets `SET_ENTITY_ALPHA` 140 on the ghosts (and `RESET_ENTITY_ALPHA` when they turn solid); the game
keeps the value (`GET_ENTITY_ALPHA` reads 140) but draws the cars solid all the same. Taking a car's
whole collision away instead (`SET_ENTITY_COLLISION` false, physics kept) is not a way: a car so treated
turned over onto the next one.

## Compatibility

Nothing in the protocol changes. Races travel as resource events over the reliable channel that every
client and server since resources have carried, under the usual event limits. The car's place rides in
the spawn message every build already reads.

| Server | Client | Result |
|---|---|---|
| Without the resource | Any | No races. Nothing else changes. |
| With it | Older than key points | `/race cp` only: the client ignores `race:draft` and sends no `race:cp`. |
| With it | Without `race.respawn` | No resets: a racer who gets out is put back in the car where it is. `race:back` is ignored, so the server's checks only refuse claims. |
| Older than the car in player records | Any | No car checks: `p.car` is nil, so `driving` counts as yes. The jump check still runs. |
| With it | Not saying which shared car it is in | The car checks never start for that racer (they are never seen in their car); the jump check still runs. |
| With it | With `race.hold` | Full races: one beam on the ground, every checkpoint on the map, seated on the grid and kept in the car, held until GO, ghosts at the start, no traffic. |
| With it | With `race.seat` | Full races as above, but the car can jump the start, the racer can get out, the engine is theirs to start, the ghosts are never let go, beams float and the game's own vehicles stay. |
| With it | With `race.world` and start marks | Races with the next two checkpoints as beams, cars made on the one grid spot without ghosts, and the racer gets in themselves. |
| With it | With four-mark `race.marks` only | Races with checkpoint markers but no start blips (the script falls back to the race's own four marks); the time, weather and traffic are the server's. A start is found with `/race list` and its place. |
| With it | Older | The script runs; no map markers. It still races, with the distance in the panel. |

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

Saved races were then checked in the game (one client, local server, an admin key): `/race new`, `cp`,
`time 21:30`, `weather rain` and `save` put the start on the map and minimap; at it the panel read
"Press E to start it"; E opened the race and the chat said so with the 60 seconds; the racer went to
the race's zone (`0x52430001` in the server log) and to the side of their grid spot, where the race's
tulip stood; the game went to 9:30 pm and rain at once; the reminder and the count came by themselves;
the racer drove (not teleported) through the checkpoint beams and finished, the results went to the
chat, and the racer was back in zone 0 with the server's time and weather.

Seen there and not as designed: the checkpoint after the next one also stood as a beam (the +1A byte
alone does not keep it to the map), so now only the next one is a race checkpoint; and a car its racer
is still sitting in when the race ends stops being shared but stays in that racer's own game until they
get out. A resource restart sends the starts
before the clients' scripts are back, so the client asks for them (`race:ask`) when it starts.

One beam, seating and ghosts were then checked in the game the same way, with a third checkpoint added
by `/race edit`: one beam stood at the next checkpoint and the other two were dots on the minimap; the
racer was put in the driver's seat as the car came (from on foot, and from another car); a shared car
made in front of the race's car (chat `/car`) did not push it away, and after GO the race's car drove
through it; past 10 s, apart, the ghost was let go (`blips`: `ghost false | ghosts 0`). A car left on
the grid spot (a racer's own, kept from an earlier race) stopped the race's car being made there
(`carspawn_blocked`), and the racer was not seated.

That build never let the ghosts go: a car passed through the race's car long after 10 s. The next
build was checked against the same list. On joining, the host cleared 71 of the game's vehicles within
a few seconds (population type 6: parked cars, the planes, a car left from an earlier race), then one
or two a second as the game made more. The car came and the player was in it with the engine running at
once; held, the throttle did not move it; F began to get out and the player was put straight back.
After GO the race's car drove through a shared car on the grid, and the hold and the ghost were let go
(`held false | ghost false | ghosts 0`). With ghosting turned on and off from the console, a shared car
let go of stopped the race's car at its bumper and was pushed, twice (closest since let go 3.2 m, from
before they parted). The beam was found 1.3 m above the ground, remade on it, and stood on the tarmac.

Resets and the server's checks were then checked in the game the same way (a start line and two
checkpoints on the Gellhorn track). After GO, F got the player out and the host put them straight back
on the grid in the race's car, repaired (`race: put back at -6787,2134,18, repaired`). A 500 m teleport
from the console carried the car up the track; the server sent the racer back within the quarter
second ("… sent back: moved 506 m in 0.3 s." in its log), the client reset at once, and the car stood on its
wheels on the grid. Joining a race from a car left the start no longer cleared that car with the
traffic (it had cleared a player's own Thrax, population type 6, the same as some traffic).

Also not checked: a wrecked car and its replacement (only the tests), the out-of-car send-back (the
client puts a racer back before the 3 s run out, so only the tests), two clients in one race, the
countdown across real latency, the minimap (it was not on screen), and whether 60 m of slack suits fast
cars.

What the checks cannot do: every position comes from the racer's own game, so a client changed to lie
(moving in steps under the speed limit, or claiming a car it is not in) is not caught. They catch the
usual cheats: a menu's teleport, a swapped or spawned car, and a checkpoint reached out of the car.

## Next

1. In the game: two clients, driving rather than teleporting, to see the count line up and the standings
   change places.
2. A dimmer look for the one after (the +1C float, the optional floats), what the trigger does when
   left on (a sound or flash on passing), and a blip route.
3. Take the car from under a seated racer at the end (a car left on the grid spot stops the next race's
   car until the traffic clearing takes it), a see-through look for ghosts, and laps.
4. Stop the exit itself rather than putting the racer back (the game's control numbers are not known
   yet).
