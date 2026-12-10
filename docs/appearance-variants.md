# Player appearance: model, inventory and visual variants

Protocol 11 clothing item hashes are not proof of visual equality: the p11.82 playtest reported matching inventory items while shirt style, pattern and hair differed between a player and their replica. An inventory worn check is not a screenshot comparison.

## Read-only candidate (current title only)

- Native hash `C876053467457493`: wrapper RVA `0x3E855A0`, worker RVA `0x3EB2130`. The wrapper reads **16 bytes from the start of the argument block** with `vmovups xmm0,[rax]`, stores them in an aligned local, and passes that local by address to the worker. The worker uses all four 32-bit lanes to reconstruct the two halves of the GUID; it calls the known ped lookup at `0x526E340`. Supply the full ped GUID using the existing GUID argument encoder, **not** a position vector, a single integer, or a pointer passed in place of the GUID. The local TSV's `v` is a register/block-copy heuristic, not evidence of XYZ semantics. The worker writes a 32-bit value and the wrapper zero-extends it in the return slot.
- The worker rejects missing ped or absent appearance data. On its supported branch it returns the first 32-bit value of a descriptor selected by `0x3997EA0` at index zero; it also yields zero for a disallowed descriptor type. In CLONE_PED the worker at `0x1E703F0` uses that same selector in one branch but copies **12 bytes**, and other branches use different suppliers. This is a candidate visual descriptor key, not a proven outfit ID or complete serialization. Zero means no usable observation here.
- Do not substitute `_GET_PERSCHAR_OUTFIT` or `_SET_PERSCHAR_OUTFIT`. They take a persistent-character registry key, not a dynamic ped GUID. Their per-model preset lookup (`0xDDDF80`) does not establish an equivalent setter for a live replica. No dynamic-ped capture/apply pair was verified; do not send an opaque descriptor, pointer, memory image, or guess a write.

A further read-only lead: the caller at `0x33AB1C8` copies a 12-byte descriptor returned by `0x3997EA0`; its downstream path reaches `0x19E4E60`. Another caller at `0x1AAB763` checks the low nibble of descriptor byte 8 and uses the word at offset 4 as a lookup key. This points to a type-tagged descriptor, not a single shader colour, and does not prove a script-level dynamic-ped setter.

## Minimal two-client check

1. On identical builds, record each owner's model, sorted equipped item hashes and the candidate read from their **own ped**. Read the corresponding replica on the observer and capture both views. Distinguish an unavailable native from a returned zero.
2. Keep the same model; change just the shirt style/colour, then just hair, then restore. Compare owner and observer after streaming settles. Repeat with a model selected from the ped menu and again after streaming out/in. Check both directions.
3. A stable nonzero difference tracking the mismatch suggests a useful key, not a verified setter. A constant or zero despite visibly different looks rules it out as a complete representation. Only test a setter once its arguments, supported models and validation are independently established; verify by both readback **and visuals** before enabling it.

## Equipped named variants (build 81)

The inventory dressing descriptor actually uses the hash of "base" when no variant is supplied. The active worn-item records can expose a named variant. SixM now sends only an item hash and named-variant hash tied to the full model ID, not the record itself. The receiver requires source item membership and checks the item and variant against its local catalog before constructing the game's normal descriptor. A later active-record read verifies the result. This does not validate a full dynamic-ped preset setter, serialization for hair, or identical in-game visuals.
