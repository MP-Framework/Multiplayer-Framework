> Historical note. See `PARTS_AT` and `STEER_AT` in the current [guard definitions](../../mods/sixm/src/native_guards.rs) for the two paths.

# p11.46 / client build 44

The latest crash is in `run-20261210-054536.log`, PID 22128, at local time
05:56:20 on 10 December 2026. The run had reloaded build 43 and installed both
p11.45 motion guards. The new fault is title+`51364BC`, reading `64` with R8
zero. Its stack is `5136380 <- 5135CA0 <- 518D3C0 <- 518CD40 <- 518C6F0`.
The final flight sample has the local player driving with a remote passenger.

The saved IDA database and original executable (SHA256
`e95020b2fa4a721db3df59fdecf75621730ac559d8835252f6c3b658d5a08993`)
confirm `mov r8,[rcx+1180h]` immediately before two scalar reads through that
pointer. This is the same part member used by the older `506E0A0` and
`5CAE950` faults, but a different consumer.

The shared specialized part pass is `518D3C0`, used by `518CD40` and
`205C1D0`. Both callers ignore its return value. Before its first helper or
state change, the new entry guard validates the state, positive-count array,
each member and its configuration at `1168h`. It requires `1180h` only when
the original consumers need it: bit 4 of `1198h` is set (steering), or any XYZ
displacement at `930h` is nonzero (`518DCC0 -> 518E030`). Integer tests of those
float bit patterns treat both signs of zero as zero. A missing required object
returns before any part is changed. The callers continue their normal outer
update flow. Empty sets and parts without physics-dependent work retain the
original behavior.

The gate preserves RAX/R10/R11, all incoming arguments, vector registers and
stack arguments. It calls no helper, retains no pointer, and replays only the
original pushes and stack adjustment at entry. It does not fabricate a part or
physics object. The signed part count retains the original empty-set behavior.

At `51364AE`, a second guard replays both displaced pointer loads and checks
R8 at the actual consumer. Null results return zero through the original
`51366C5` epilogue without writing a new steering result. The installer checks
the original function prologue and epilogue as well as the patch site before
using this unwind. Present pointers execute the original scalar arithmetic.
This also covers callers outside the specialized pass and a disappearance after
an earlier admission check.

All 65 client tests pass. The new native tests execute the displaced prologues,
the actual steering epilogue and scalar operations, and cover missing state,
array, first/later members, configuration, required physics, optional physics,
each displacement axis, negative zero and NaN. They verify register/vector
arguments and the fifth stack argument on the valid path. Release validation
maps the actual prepared title and checks both new installed jumps.

Freeze/collision native handlers and the pose hook were also reviewed. The
available evidence does not establish which operation removed this member, so
their behavior was not speculatively changed. These checks validate the logged
null-read fix and part admission rules; they do not establish an end-to-end
multiplayer stability soak.
