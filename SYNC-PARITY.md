# sync-parity: other players, NPCs and traffic as smooth as GotTwoApples MP

Working branch for making sixm's sync match GotTwoApples MP
(https://github.com/TideOPL/GotTwoApples, branch `mp-v2`, `mp/src/sync/`).
This file is the shared board: claim a workstream before starting so two
agents never edit the same files.

## How to work here

1. Branch off `sync-parity` as `sync/<workstream>` (for example `sync/onfoot`).
2. Claim the workstream: put your GitHub handle in the Owner column below
   and push that edit to `sync-parity` first.
3. Stay inside the workstream's files. If you need a shared file
   (`net.rs`, `puppets.rs`, `proto.rs`, `Cargo.toml`), say so in the row
   and keep the change small.
4. Open a PR into `sync-parity` (not `main`). Each PR shows its before and
   after numbers from the flight recorder (below).
5. Keep the wire compatible with build 184 clients, or bump the protocol
   version on purpose and say so in the PR.
6. Code ported from GotTwoApples is GPL-3.0-or-later, by TideOPL: credit it
   in the module's doc comment.

Tests (one cargo at a time):

```
cargo +1.98.1-x86_64-pc-windows-msvc test --no-fail-fast -j 2 -p larp-net -p sixm-script -p sixm-server -p sixm -- --skip shared_drive_on_a_bad_link
```

## How to measure

The client's flight recorder writes `%LOCALAPPDATA%\larp\logs\sixm-flight.txt`
(the last 90 s, every 250 ms) and `sixm-flight-prev.txt` (the run before).
Each remote player line has `do=` (state), `err=` (metres between the copy
and where it should be), `snaps=`, `rtt=` and `age=`. Report `err` p50/p95
per state, the number of snaps, and for NPCs and traffic the counts of
`object N removed` / `owned by` and `puppet: found ...; placing` in
`sixm-host.log`.

## Baseline (build 184, 16 players, public server, RTT 30-250 ms)

| What | Now | GotTwoApples feel |
|---|---|---|
| On foot, sprinting | err p50 2-5 m, p95 up to 12 m | under 1 m |
| Ragdolled / knocked over | err p50 9 m, p95 12 m | follows the fall |
| Boarding a car | err p95 6-7 m; `waiting_for_host_position` 40 m | seat taken in place |
| Walking / standing | err p50 0.3-1 m | ok already |
| NPC copies | spawned again and again (137 in 10 min, several a second); earlier test: one NPC snapped 18 times a second for 2 min at the 6 m snap limit | made once, glide |
| Traffic copies | ~11,600 removals in 10 min; copies up to 38 m behind (`traffic_stall`) | stable copies |
| Car wheels / brake lights | fixed on this branch (merged `carinput-guard`) | real-time |
| Player models / outfits | old clothes kept whenever one item fails (`outfit_dressed` 11/18 with 7 refused, 29/31, 30/32 repeating every 3 s); arms in bodies; player cars held for good, late direct cars retired unclaimed | right model, right clothes, every car shown |

## Workstreams

| # | Workstream | Main files | GotTwoApples reference | Owner | Status |
|---|---|---|---|---|---|
| 1 | On-foot fast movement: 30 Hz send, clock offset (4-timestamp), velocity extrapolation, adaptive interpolation delay | `mods/sixm/src/net.rs` (send rate), `puppets.rs` (foot part), `walk.rs`, `crates/larp-net` (clock) | `mp/src/sync/players/` | TideOPL (`sync/onfoot`) | merged into sync-parity, needs in-game test |
| 2 | Ragdoll, falls and hits: copy follows the ragdoll instead of snapping | `puppets.rs` (ragdoll), `combat` | `mp/src/sync/players/` | TideOPL (`sync/onfoot`) | merged into sync-parity, needs in-game test |
| 3 | Boarding and leaving cars: no 40 m `waiting_for_host_position`, no 6 m boarding error | `ride.rs`, owner branch of `objects.rs`; shared: one gate in `puppets.rs` (vehicle part); test in `crates/larp-net/src/lib.rs` | `mp/src/sync/players/`, `vehicles/` | TideOPL (`sync/boarding`) | PR into sync-parity, needs in-game test |
| 4 | NPC copies: made once and kept; no spawn loop, no snap loop | `npcs.rs`, NPC part of `puppets.rs` (one line in `steer_on_foot`) | `mp/src/sync/population.rs`, `entities.rs` | TideOPL (`sync/world`) | merged into sync-parity, needs in-game test |
| 5 | Traffic copies: stable ownership, no remove/re-add churn, no stalls | `npcs.rs` (traffic), `parked.rs`, `world.rs`, `crates/larp-net/src/feed.rs`; shared: `AMBIENT_ADMIT` by `PED_FAR` in `server.rs`, one block in `steer_vehicle` (`puppets.rs`) | `mp/src/sync/vehicles/`, `population.rs` | TideOPL (`sync/world`, `sync/traffic`) | `sync/world` merged into sync-parity; `sync/traffic` (put-back copies drive on) in review, needs in-game test |
| 6 | Player models and outfits: right model, bones and clothes every time; remote cars always appear | `outfit.rs`, `pose.rs`, held cars in `puppets.rs` | `mp/src/sync/players/` | TideOPL (`sync/appearance`) | merged into sync-parity, needs in-game test |

| 7 | Server rate limit: "you are sending too much" drops game-critical events | `crates/larp-net/src/server.rs`, `event_allowances.rs`; flight sender in `mods/sixm/src/net.rs` | - | TideOPL (`sync/ratelimit`) | merged into sync-parity, needs in-game test |

## Log

- Branch made from `main` 2ee90db (build 184, frame generation fix) with
  `carinput-guard` merged (driver inputs work under build 182's crash guard).
- 7: both "you are sending too much" notices in session 2026-12-12-2034 come
  35 ms after `recorder: sent 450 lines (auto seat_stuck)`: the flight report
  was 450 `sixm:flight` events in one frame against one 60-event allowance
  for everything a player sends. The rest of a game's mix is about 4 a second
  (`sixm:stats` 1.5-2.2/s of `ev=` lines plus 15 peer lines every 10 s,
  `save:ped` every 2 s). Server: an allowance per resource (name before the
  first `:`); chat and commands share one of the old size; `sixm:flight` and
  `sixm:stats` get 480 at once then 10/s. Client: the report goes out 30
  lines at once then 15 a second (~30 s), so older servers take it whole too.
- `sync/world` (workstreams 4 and 5): parked cars and drivers were shared
  out to 400 m but the server keeps them only to 280 m, so 7,157 of 11,652
  removals in the 10-minute session came on the server's 2 s look and were
  shared again within half a second; now shared within 230 m
  (`server::AMBIENT_ADMIT`). An NPC copy is walked to its owner's place and
  put there only after 400 ms past the limit, with a growing wait after a
  snap that did not hold (was up to 22 a second). A stalled traffic copy
  more than 12 m behind its moving owner is put back on the owner's road
  (none were before past 28 m or 18 m/s). No wire change.
- 2026-12-12 `sync/traffic` (workstream 5): in session 2026-12-12-2218 a
  stalled traffic copy put back on its owner's road stood where it was put
  and was put back again every 3 s, further behind each time (car 195057:
  15.3, 23.2, 35.6, 48.1 m; `stalled_ms` 2944-2977, the cooldown). A road
  copy that stands sleeps: velocity writes and `ACTIVATE_PHYSICS` read back
  0 and only `SET_VEHICLE_FORWARD_SPEED` sets it going (#28). Player copies
  get that push every 0.5 s; traffic copies were left to `traffic_push`,
  which never pushed (`kick=0` on all 15 `traffic_stall` lines of the 20:34
  and 22:18 sessions), and the put-back's own push went out in the frame the
  car was moved. Now a traffic copy is pushed along its nose at its owner's
  speed on the ticks after a put-back (every 0.1 s for 1.5 s while under
  1 m/s), and when asleep behind a moving owner (every 0.5 s), never into
  someone on foot or a car in its lane (`ev=traffic_wake`, `refused=`).
  `traffic_stall` now says which check refused its kick (`refused=`), and
  NPC copies' recover lines carry their owner's round trip (was always
  `rtt_ms=0`). No wire change.
- 2026-12-12 `sync/appearance` (workstream 6): wanted items a model will
  not wear are given up after 3 requests and no longer keep the last look's
  clothes on; received poses write only bones known as animated, places of
  the root and hips only, and never a skeleton that changed hands; a held car
  request claims a late direct car or is asked for again 8 s after its window
  (`ev=vehicle_hold_late`, `ev=vehicle_hold_retry`, `gate_drawables`).
- 2026-12-12 `sync/boarding` (workstream 3): the 40 m `waiting_for_host_position`
  in session 2026-12-12-2034 was #44 driving off in car 61078, which this
  game (#16) had spawned and still owned. The owner's copy stood where it was
  parked (one fixed point fits all 19 waiting samples to 0.4 m, 1.3 m from
  our player), the server refused #44's requests for it from more than 15 m
  of that spot, and their copy waited 42-48 m away until they drove back
  past it; the car changed hands at flight 495.7 s, the moment the copy went
  from waiting to boarding. Now the owner's copy goes with a player who
  drives it off (`ride::handover_driver`, `ev=car_handover_follow` /
  `_done` / `_end`), so the server has the car where they are and their
  next request (1 a second) goes through; the server rule is unchanged. A
  copy already kept with its car no longer falls back to waiting when the car
  lags in a turn (11.9 m at 506 s), up to `RIDE_KEPT`. No wire change; needs
  an owner on this build.
