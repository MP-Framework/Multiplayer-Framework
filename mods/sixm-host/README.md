# SixM host bridge for Neo

This is a separate DLL for Neo's existing mod loader. It does not modify or
recompile Neo. Its runtime supplies the full SixM mod API v4, invokes
`larp_mod_main`, schedules script ticks and native calls, polls host input,
and supports typed text and native fallback panels. SixM's own embedded NUI
helper continues to render the browser menus.

Neo Test 5's loader calls `LoadLibraryW`; it does not implement SixM's API.
Loading `sixm.dll` alone therefore does not initialize SixM. Install the bridge
in the top-level mods folder and SixM in its nested folder:

```text
LarpNeo/
  bin/larp.exe             # original Neo, unchanged
  mods/sixm_host.dll       # Neo loads this
  mods/sixm/sixm.dll       # the bridge initializes this
```

Only the exact NVIDIA Neo Test 5 and the known retail title are selected for
the initial compatibility test. Other runner/title versions need verification.
The API v4 crate is kept separate from this source tree's original API v3;
no older table is relabelled or passed off as compatible.

Build from an MSVC developer shell:

```powershell
cargo test --offline -p sixm-host -p solo-hle --lib
cargo build --offline --release -p sixm-host
```

Run `tools/Install-NeoBridge.ps1` with `-NeoRoot`, `-SixmDll`, and `-LarpProfile`
(the existing regular launcher's JSON profile). It copies save data only when
Neo has none, sets up a separate mod configuration and cache, and adds
`Play SixM Neo.cmd`. It does not replace the regular launcher's profile.

The isolated Neo profile uses **Home** for the SixM browser, **F8** for the
console and **F3** for the spawn menu. Neo keeps F7 for first-person view.
The original title, executable and existing SixM warm cache stay unchanged.
Neo's first shader cache build can be lengthy; regular Larp shader/image caches
are not reused because Neo Test 5 explicitly uses different keys and formats.

Check `mods/sixm-host.log` for the actual API version/size, successful title/TLS
discovery, native count, mod initialization and NUI errors. `logs/sixm-control.txt`
accepts host commands, for example `test1 mod sixm nui status`, on the game
thread once the bridge is ready. Do not claim working NUI from a successful
build alone: verify the browser menu in a real Neo session.

Current validation: four host/input tests pass. A separate Windows process
loads the built DLL successfully and reads API version 4, table size 184.
That smoke process intentionally has no game executable and therefore logs
that no title was installed; it is not a Neo gameplay test. Live NUI rendering,
native calls and input capture still need a real Neo run.
