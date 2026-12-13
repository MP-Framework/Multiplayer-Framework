> Historical note. The [guard definitions](../../mods/sixm/src/native_guards.rs) retain `MOTION_ENTRY_AT` and `MOTION_AT`.

# p11.45 / client build 43

The latest local run (`run-20261210-052833.log`, PID 23232) installed build 42
and all its guards, then faulted at title+`3D0374C`, reading address `28` with
RAX zero. This is another unguarded result of the vehicle component lookup
`4DA0DF0`. The local player was in a vehicle in the final flight sample.

The saved matching IDA database and original executable agree on the path:
`2C1E80 -> 3CFED30 -> 3D03610`. This physics phase does not pass through the
previous release's `3D01280` boundary. In `3D03610`, a missing lookup result
reaches `test byte [rax+28h],4`; the existing bit-set exit is `3D03966`.
That exit restores XMM6-XMM10, the stack and saved GPRs without retaining a
lock or allocated temporary from this branch.

Build 43 checks at the separate phase entry (`3CFED30`), before its first
getter or side effect. Only pool-2 vehicle handles are checked. A missing
component returns zero; other pool types bypass the lookup. The added lookup
preserves all volatile GPRs and XMM0-XMM5, supplies aligned call shadow space,
and restores the original incoming stack before replaying the 19 displaced
bytes. Those bytes contain only pushes and a stack adjustment, with no relative
operands. The caller does not consume the phase's return value.

A second check at `3D03745` replays the original lookup immediately before the
faulting access and uses the existing exit for a null result. Present records
keep the original condition: bit 4 SET exits here, whereas the earlier
`3889977` consumer exits when that bit is CLEAR. An admission check does not
protect against a component disappearing during intervening callbacks.

The native tests execute both paths, including the real displaced entry
prologue and its inverse, a lookup that overwrites volatile argument registers,
preserved RCX/R8/R9/XMM1 arguments, other pool types, and the consumer's null,
bit-set and bit-clear cases. All 63 client tests pass. The load-only smoke test
also checks both new jumps in the actual prepared title image.

Traffic cleanup now delegates hiding/freezing to `retire_car`, which checks
local-player occupancy first. Previously `npcs::delete_car` performed those
mutations before reaching the check. This is an independent confirmed ordering
bug; the crash evidence does not establish that it caused the missing component.

The delete/release native implementations were reviewed in the saved database.
No speculative substitution of release for delete was made: acceptance of a
release is not evidence of deletion, and abandoning hidden mission vehicles
could accumulate entities. Neither the component's originating removal nor a
two-client gameplay soak has been established by these unit/load-only checks.
