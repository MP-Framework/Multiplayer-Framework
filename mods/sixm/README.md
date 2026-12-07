# sixm

Multiplayer for the title under larp, in three parts:

- `mods/sixm`: the game's side, a larp mod (`mod sixm ...`).
- `crates/larp-net`: the network over QUIC (quinn). Reliable messages (hello, pings, chat, joins and
  leaves) go as JSON on one stream; player states go as unreliable datagrams.
- `apps/sixm-server`: the server, which holds who is in and relays, plus `bot`, a headless client.

No Rockstar or Xbox Live services are involved. A player is a local key (`identity.key` in the mod's
data folder) plus a name. The server checks the key by challenge and signature. The same key proven
again (a game that crashed and came back before its old connection timed out) takes over: the old
connection is closed and leaves as usual.

## Run it

```powershell
target\release\sixm-server.exe                                  # serves on 0.0.0.0:30120
target\release\sixm-server.exe bot 127.0.0.1 --name bot1 --walk # a client walking a circle
target\release\sixm-server.exe bot 127.0.0.1 --name w --path walk1.csv --model 0579851101e049d1
```

In the game, with `sixm.dll` in `%LOCALAPPDATA%\larp\mods`:

| command | what it does |
|---|---|
| `mod sixm name <name>` | the name to join as (kept in the mod's data folder) |
| `mod sixm connect <ip[:port]>` / `disconnect` | join a server or leave it; a dropped connection is tried again (2 s, then doubling up to 30 s) until `disconnect` |
| `mod sixm players` | everyone, with ping (every player is pinged every 3 s) and latest state |
| `mod sixm ping <id>\|all` / `say <text>` | ping a player at once, or chat (shown on screen) |
| `mod sixm puppets [on\|off]` | other players' puppets, with tracking error since the last report |
| `mod sixm record <name>` / `record stop` | write the player's states to `<name>.csv` for `bot --path` |
| `mod sixm spawn [model] [ahead]` / `walker` / `car [model] [ahead]` | spawn a ped, a walking ped or a vehicle (the Tulip, 3d45e1e69ec09232, by default; put on its wheels) |
| `mod sixm walk <id> ...` / `stop` / `obey` / `health` / `del <id>\|all` / `list` | steer (along the navigation mesh, around obstacles), change or remove what was spawned |
| `mod sixm find [r]` / `cars [r]` / `model` | adopt a nearby ped; vehicle models near the player; the player's model |

## Phase 2: how other players show

- **State.** Each client sends its state 20 times a second (larp-net `PlayerState`, protocol 3):
  - position, heading in degrees, speed, and velocity in a vehicle;
  - health, and the weapon (a 32-bit hash);
  - flag bits: walking, running, sprinting, in a vehicle, driver, jumping, crouching;
  - in a vehicle, its pitch and roll and the player's seat (-1 the driver, 0 and up passengers);
  - the vehicle's model and the ped's model, both 64-bit;
  - the sender's clock in ms.
- **Puppets** (`puppets.rs`).
  - Every other player becomes an obedient ped. It plays 100 ms behind the newest state, on the sender's
    clock, interpolated between the two states around that moment.
  - On foot it is steered with TASK_GO_STRAIGHT_TO_COORD, aimed ahead of where it should be and at the
    sender's pace (walk 1, run 2, sprint 3). More than 6 m off, it is put in place.
- **Vehicles are synced by their driver.**
  - A driving player's puppet gets a vehicle of the same model, put in the driver's seat.
  - The vehicle is pushed by velocity: the driver's, plus twice the gap. Its heading is eased toward
    the sender's. More than 12 m off, it is put in place.
  - It stops for anyone on foot in its lane (the player, a spawn, anyone) out to about 0.8 s of travel,
    is never put in place onto someone, and is not spawned onto someone. (Before this a replayed path
    drove the puppet car through the player and killed them.) `mod sixm puppets` counts the ticks it
    stood still.
- **Passengers.** A passenger's puppet looks for a puppet vehicle of the same model within 8 m and is
  put in its seat ("riding"). With none near, it drives a copy of its own. Checked live: seat 0 of the
  driver bot's puppet car held the rider bot's puppet.
- **Jumps.** A jump starts when JUMPING turns on: TASK_JUMP, then the puppet is left alone for 1.1 s,
  since a new go-to task cuts the jump short. `mod sixm puppets` counts jumps (5 in 20 s for
  `--jump-every 4`).
- **Tilt.** A puppet vehicle more than 15 degrees off the sender's pitch or roll gets the whole rotation
  (a roll-over, a jump); below that the game's physics are left to it.
- **Fake client.** `bot --path` plays a recorded csv in a loop, with velocities from the path. `--seat N`
  rides as a passenger, `--jump-every S` jumps every S seconds, `--crouch-every S` crouches for S of
  every 2S seconds. Record csvs carry pitch, roll and seat in fields 8 to 10 (older 8-field ones still play).

### Not there yet

- **Crouching.** The player crouches with the left stick (`pad ls`), but nothing reads it yet: no config
  flag 0 to 2000 changes, the action-mode and stealth natives are false or absent, and the known head
  bone tags don't work here. `world::is_crouching` stays false (`CROUCH_FLAG` is `None`), so CROUCHING is
  sent by bots only, and puppets don't crouch (no stance native found).
- **Weapons on puppets.** The weapon hash is sent, but this build has no GIVE_WEAPON_TO_PED (weapons go
  through an inventory system), so puppets stay unarmed.
- **Armour.** This build has one health bar and no armour natives: nothing to sync.
- **Tilt** was only checked with level recordings; a recorded roll-over hasn't been replayed yet.

Tracking measured on one machine (localhost), with bots replaying recorded paths. A path's loop wraps
by teleporting back to its start, so each wrap shows as one "put in place" and a large max error; a
soak of about 3 minutes had no other snaps and no native faults:

| puppet | mean error | max error | put in place |
|---|---|---|---|
| on foot | 0.3 to 1.7 m | about 2 m | only at the loop's wrap |
| driving, at up to 13 m/s | 0.4 to 0.8 m | about 5 m | only at the loop's wrap |

## What the game's side rests on (see `larp-mod-api/natives/ours.json`)

- **Create natives are asynchronous.** CREATE_PED and CREATE_VEHICLE give back a promise, not the
  entity. sixm finds the new entity a frame later with GET_CLOSEST_PED or GET_CLOSEST_VEHICLE, by place
  and model, and excludes the player, its own entities, and whatever was nearest before.
- **Script class.** They are refused unless the calling script's class may own entities. larp calls
  every mod native as the story's thread, through its own run context, in arena 2 (`apps/larp/src/mods.rs`,
  `CurrentThread`).
- **Units.** Headings are radians in this build. Model hashes are 64-bit; vehicles are kind 5 in the
  model store and peds kind 6 (`mod probe models [kind]` lists them).

## Pitfalls found (and how they are handled)

- **Walking into things.** TASK_GO_STRAIGHT_TO_COORD walks a straight line: a spawn sent past a car
  walked into the car. `walk` and `walker` use TASK_FOLLOW_NAV_MESH_TO_COORD (`world::go_to_around`),
  whose settings go by pointer, not over the slots. The title loads their +8h and +48h as aligned
  16-byte vectors, so the settings must start 8 bytes past a 16-byte boundary; a 16-aligned buffer
  faulted (title+0x56DD013). Puppets keep the straight walk: they follow the sender's exact path.
- **GET_CLOSEST_PED leaves the player out.** Checks for "someone here" look at the player's position
  themselves, then ask GET_CLOSEST_PED for anyone else.

- **Deleting an occupied vehicle.** Deleting a vehicle with the player in it (it happened at a mod
  reload) corrupted the title's deferred-destroy queue, and the game faulted seconds later.
  `world::delete` now puts every occupant beside the vehicle first. Vehicles go a frame after
  DELETE_VEHICLE, so `del` says "deleting" and `list` drops them once gone.
- **A faulting task native.** TASK_GO_STRAIGHT_TO_COORD faulted once (title+0x13B42CF, the task record's
  empty +28h while replacing a ped's previous go-straight task) when re-given every 250 ms to an animal
  puppet. Puppets now re-task once a second, or sooner on a change of pace or direction or a growing
  error. If larp blocks the native for the run after a fault, puppets are placed every tick instead.
- **Cancel-unsafe reads.** larp-net read reliable messages inside `select!` beside the datagrams, and a
  read dropped half-way desynced the stream ("a message of 578036347 bytes"). Each stream is now read by
  a task of its own into a channel (`proto::reader`). The test `chat_survives_a_flood_of_states` fails
  without the fix.
