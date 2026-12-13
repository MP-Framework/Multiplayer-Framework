> Historical note. See `COLLISION_AT` in the [guard definitions](../../mods/sixm/src/native_guards.rs) and `collect_retired` in [puppets.rs](../../mods/sixm/src/puppets.rs) for current cleanup.

# p11.47 / client build 45

## Latest collision crash

`run-20261210-062050.log`, PID 15292, confirms build 44 and all sixteen guards.
It ends at local time 06:25:12 on 10 December 2026 with a null read at
title+`505AC2F`. The last flight sample has the local player driving near
another player's car. The fault is in `505AB70`, reached via
`505A3A0 <- 3D42980`, a separate collision-event update job.

The saved matching IDA database and original executable confirm that the
collision query found another vehicle (RBX), distinct from the current entity
(RSI). Its `4DA0DF0` component lookup returns zero, then the original code tests
`[rax+28h] & 6` without checking. Admission checks on the current vehicle cannot
establish the lifetime of that other collision target.

The guard at `505AC22` replays the original EBP handle load and lookup argument,
checks the result, and sends a missing result to the existing common collision
continuation at `505AC46`. Present records retain both original flag-bit tests.
Valid records resume at `505AC35`, which loads the next call's EDX and ECX
arguments normally. The common continuation, including `19BD50`, was reviewed;
it processes additional collision events and is not replaced by an early RET.
No synthetic component is returned and no pointer is retained.

## Entity retirement

The source review found four independent violations of the intended retirement
policy. They are corrected in this build:

- Ambient NPCs now enter the same deduplicated retirement queue as puppets,
  rather than calling DELETE_PED immediately.
- Ped/vehicle occupants are detached before the grace timestamp. If a new
  occupant appears later, the final deletion check detaches it and returns to
  the collector for another full grace. Unknown occupancy/seat reads defer
  deletion. All reported passenger seats are inspected, including rear seats
  beyond the former fixed five-seat scan. A local player who entered after an
  earlier occupancy snapshot is never ejected by the final check.
- The full 128-bit guid consumed by DELETE_PED/DELETE_VEHICLE acknowledges the
  native request. An accepted request is removed from our queue even if the
  engine has not physically destroyed the entity yet. The old immediate
  DOES_ENTITY_EXIST test could resubmit a pending destruction request.
- Unload no longer bypasses age and rate limits to bulk-delete pending objects.
  Hidden objects are restored; safe unoccupied ownership is returned with the
  ordinary SET_ENTITY_AS_NO_LONGER_NEEDED native. An occupied or unknown-state
  vehicle is not handed off by that unload branch.

The saved native implementations `141A232E0` and `144AB70F0` confirm the
16-byte in/out deletion guid behavior; `141556AB0/141556B00` establish the
release operation used for unload handoff. These changes repair source-level
lifecycle errors. They do not establish which one caused the recorded faults.

## Preceding allocator crash

`run-20261210-061515.log`, PID 16388, contains a different failure at
`55AA57A`, three seconds after a 4.6 km teleport started. The allocator's
free-block search (`55AA530`) found a block whose self-address cookie did not
match. Allocation of a 304-byte streaming object (`7B6260`) detected it; that
does not identify the writer that corrupted the block earlier.

The allocator stack, spawn layouts, skeleton composition and teleport/retirement
paths were reviewed. The allocator assertion remains enabled. The lifecycle
changes remove concrete unsafe ordering/retry behavior, but the corruption's
origin and its resolution have not been established by the supplied stack.

## Validation

All 68 client tests pass. New native execution tests cover missing collision
targets, flags 2/4/6/8/0, the shared continuation and the original next-call
arguments. A typed fake native host verifies unknown occupancy, late detachment,
rear-seat occupants, failed seat reads, declined deletion and consumed requests
whose engine entities still exist. Unload tests cover unknown/occupied/clear
entities at zero, normal and extended ages without a deletion bypass.

The final signed DLL is checked in the actual loader-prepared title image;
both final asset hashes and the Ed25519 signature are verified before release.
Gameplay stability, including the earlier allocator fault, remains unconfirmed.
