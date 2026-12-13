> Historical note. The [guard definitions](../../mods/sixm/src/native_guards.rs) still include both `BOUNDARY_AT` and `SECOND_VEHICLE_AT`.

# p11.44 / client build 42 follow-up

The build-41 crash at `388997E` was confirmed in a run that had installed every
p11.43 guard. The failing function (`38898B0`) is another consumer of the same
vehicle lookup (`4DA0DF0`) used by `35F4320`. Their shared per-entity dispatcher
is `3D01280`. Checking one consumer did not protect the subsequent consumer.

The new boundary guard is at `3D012A9`, after the dispatcher saves its arguments
and nonvolatile registers, and before any original component getter, lock or job
submission. It checks pool bits `3E0000h` against `40000h` before invoking the
vehicle lookup. Missing pool-2 components return zero using an exact inverse of
the completed prologue. Peds and all other pool types bypass the vehicle check.
A valid vehicle executes both displaced component getters, preserving their
handle arguments, R13/first result and RAX/second result before resuming at
`3D012BA`. The outer caller does not use the dispatcher's return value.

A second guard at `3889977` replays the later consumer's original lookup call,
checks its result before the DWORD load, and sends null results to its existing
bit-disabled exit at `3889FCE`. It preserves the original loaded DWORD and flag
branch for present records. This check remains necessary because an earlier
boundary check does not establish a lifetime lock over intervening callbacks.
No fabricated record is returned, no lookup is globally overridden, and no
stale pointer is cached. Existing p11.43 guards remain installed.

New native tests execute the actual shared-caller prologue and epilogue, covering
missing and present pool-2 vehicles, peds and other pool types, normal getter
order/results and arguments, and the later consumer's missing/disabled/enabled
records. All 61 client tests pass. Byte signatures and both original continuations
were verified against the matching executable and saved IDA database.

This fixes the additional observed update path and prevents dispatching an
already incomplete pool-2 vehicle at this boundary. It does not prove that every
engine component lifetime or unrelated historical crash has been resolved.
