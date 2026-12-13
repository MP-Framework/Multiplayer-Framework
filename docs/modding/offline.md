# Script work without a server

From the repository root run `python tools/check_docs.py`, then
`python tools/script_help.py ui.card`. Search any word, not just names.
Results point to a source file and line in the [reference](reference.md),
[recipes](recipes.md) or these notes. Ctrl+click a result in a compatible
terminal to open your editor. Function names are checked against registrations;
argument text is documentation, not inferred type information.

Neither example is bundled by default. The [card test](../../crates/sixm-script/tests/bulletin.rs)
and [map test](../../crates/sixm-script/tests/map_recipe.rs) run in isolated
script VMs in the normal test suite, not in the game. They do not test rendering.

## Bulletin

The [host](../../examples/bulletin/server.luau) starts one 15-second window.
The [client](../../examples/bulletin/client.luau) asks when its listeners are
ready. Each connection gets at most one reply, addressed using the server's
sender ID. Missing ui.card or a missing overlay means no card. Time is
remaining at dispatch, not receipt. This is a public example, not private
messaging or guaranteed delivery. For one recipient check the authenticated
sender against your intended recipient before replying.

## Local map data

The [local helper](../../examples/map_recipe/symbols.luau) is an example,
not a built-in API. No map display or replication. Each new client runs the
[same recipe](../../examples/map_recipe/client.luau); runtime edits are local.

- `Symbols.add(target, label, rgb, size, opacity, range, radius)` returns a
  local handle or nil. Target: position table with x,y,z or positive player
  ID. At most 64 entries. Label: up to 48 bytes without control characters.
  Colour: 24-bit integer. Size 0.25-4, opacity 0-1. Horizontal range in metres
  0-100000 (zero unlimited). Radius 0 for a point, 0.5-100 for a circle.
- `Symbols.read(handle, viewerPosition)` returns a copy with position, style
  and circle membership, or nil if stale, unknown, absent or out of range.
  A player target resolves by current ID, not persistent identity. Remove it
  on departure if you do not want to follow that ID again.
- `Symbols.remove(handle)` succeeds once. Stopping clears all data.
