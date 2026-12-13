> Historical note. The [world plan](../world/README.md) carries the goals forward. The [wire format](../../crates/larp-net/src/proto.rs) now includes a seat parent, not just a model.

# Shared ambient traffic and crowds

## Verified in p11.96 / build 92

- The public server enabled traffic. Two clients briefly mixed builds 91 and
  92 after restart, then both reported 92. Protocol 11 alone does not negotiate
  an ambient traffic feature level.
- Moving cars are usually represented by a driver's ped record with a car
  model, not by a persistent shared vehicle ID and a list of seats. The
  registry's standalone vehicle counts do not measure that traffic.
- Local traffic and replicas can coexist. Parked cars contributed to the same
  coverage threshold as verified NPC drivers. The result could suppress
  standalone traffic even though no moving replicas had appeared.
- Local retirement of distant NPCs ran before server handoff distance.
- NPC car creation lacked the equivalent occupied-site gate. A stale moving
  sample could decay to speed zero and incorrectly authorize hard recovery.
  Build 92 telemetry logged corrections up to roughly 200 m; the recording
  does not prove local passengers were aboard.
- Initial registry seeding does not carry the most recent complete entity
  state. The receiver waits for a datagram before materializing traffic.
- With no exact shared vehicle ID in player motion, same-model cars can make
  seat binding ambiguous. An NPC boarding an already tracked parked car also
  does not preserve a replicated driver/vehicle relationship.

## Implementation sequence

1. Fix the observed overlap, retirement, density, and false parking paths.
   Keep movement and parked-ped telemetry separate and aggregate it.
2. Add a separately negotiated traffic format. A server-issued vehicle
   instance has an owner generation, model, pose, damage and appearance.
   Drivers and passengers link to that instance and seat with one reciprocal
   binding. A car stays the same across parking, boarding and disembarking.
3. Have the server lease nearby population simulation to a stable owner, with
   explicit handoff and monotonic generation. Seed interested clients with
   complete, recent entity snapshots; use bounded motion deltas thereafter.
   Keep the old copy until a confirmed replacement is ready, with a deadline
   and authority fence. Do not assign ownership based solely on local model
   and distance or assume a silent player has gone.
4. Use a bounded exact-title vehicle enumerator. Distinguish unavailable
   enumeration from an actual empty road. Keep local population as a fallback
   outside shared coverage and preserve mission-owned entities.
5. Once the cohort supports the new format, enable it together for that mode.
   Do not make global client build equality a substitute for an explicit
   traffic capability or interest scope.

## Acceptance checks

Two clients in the same area see the same shared entity IDs, models, paint
and seats. Verify busy road traffic, two same-model cars at one junction,
a parked-to-driven transition, multiple passengers, owner leaving while an
observer stays beside the car, late join with delayed movement packets, and
brief loss/jitter. Assert one car per ID, no collisions caused by replication
overlap, no clear before verified local binding, and no hard recovery based
on stale data. Check both game modes independently and keep full vanilla
ambient simulation outside shared areas.
