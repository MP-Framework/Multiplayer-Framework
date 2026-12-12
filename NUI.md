# SixM browser UI (NUI)

Windows SixM clients built with the NUI helper can display transparent HTML, CSS
and JavaScript pages above the LARP game window, without changing the LARP binary.
The isolated helper uses the Microsoft Edge WebView2 Runtime. If it isn't
available, the game can keep running without browser panels; use F8 `nui status`
to check the last error. The existing native menus and regular scripts don't
require WebView2.

## Add a page to a resource

```toml
client_scripts = ["client.luau"]
ui_page = "ui/index.html"
files = ["ui/index.html", "ui/main.css", "ui/main.js"]
```

List the entry and every asset explicitly. Build npm frontends into static
assets first. The existing resource transport caps the whole bundle at 768 KiB
including scripts and bundle metadata. Binary assets cost extra in transport.
Bundle dependencies locally; remote pages and CDN dependencies aren't supported.
No additional HTTP listener or network port is needed.

In `client.luau`:

```lua
RegisterNUICallback("save", function(data, cb)
    if type(data) ~= "table" or type(data.name) ~= "string" then
        cb({ ok = false, error = "Expected a name" })
        return
    end
    cb({ ok = true })
    SetNuiFocus(false, false)
end)

register_command("myui", function()
    SetNuiFocusKeepInput(false)
    SetNuiFocus(true, true)
    SendNUIMessage({ action = "open" })
end)
```

In the browser:

```js
window.addEventListener('message', ({ data }) => {
  if (data?.action === 'open') openPanel();
});

const response = await fetch('/save', {
  method: 'POST',
  headers: { 'Content-Type': 'application/json' },
  body: JSON.stringify({ name: 'troid' }),
});
const result = await response.json();
```

Treat callback data as untrusted input. Reply once with `cb(...)`; a browser
callback isn't authority to change a server state. Validate on the server too.

`SetNuiFocus(keyboard, cursor)` gives an interactive page the active focus.
Call `SetNuiFocus(false, false)` to release it. A page can still render a HUD
without requesting focus; use a transparent page background and hide your modal
in response to a close message. `SetNuiFocusKeepInput(true)` disables SixM's
explicit game-input block. It doesn't duplicate ordinary Windows keyboard input
from the browser into the game. An F8 console or native SixM menu takes priority
whenever it is open. F8 `nui release` clears resource focus. If the browser has the keyboard,
use Ctrl+Shift+F8 to give it back. Stopping the
resource or disconnecting removes the pane.

## Try the demo

On a separate test server, copy `examples/nui_demo` into its resources folder.
Refresh and start `nui_demo` in the server console if needed. Join with a
NUI-enabled SixM client in windowed/borderless mode. Run `/nuidemo` in chat
(or F8 `execute nuidemo` then close F8). Type a short phrase and click **Send**;
the output should echo it from Luau. Press Esc or click × and confirm the game
gets its controls back. Repeat after restarting the resource, resizing the
window, and reconnecting. F8 `nui status` reports loaded pages and focus.
A host-side game-frame capture may omit the browser because it is composited
over the game window.

## Building an NUI-enabled client

Use `tools/build_nui.ps1` from a Rust/MSVC shell. To build manually from the
repository root on Windows:

```powershell
cargo build --release --locked -p sixm-nui-host
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "target" }
$env:SIXM_NUI_HOST_EXE = (Resolve-Path (Join-Path $target 'release/sixm-nui-host.exe')).Path
cargo build --release --locked -p sixm --lib --features nui-release
Remove-Item Env:SIXM_NUI_HOST_EXE
```

The helper is embedded in the DLL, so the existing signed updater and normal
mod install don't need a separate download. Never package a production NUI
release without building the helper first. An ordinary developer build without
the env variable intentionally doesn't launch a separate executable.

## FiveM compatibility

The intended compatibility surface is full-screen browser resources with JSON
messages and Luau callbacks, based on the
[fullscreen NUI contract](https://docs.fivem.net/docs/scripting-manual/nui-development/full-screen-nui/)
and [callback contract](https://docs.fivem.net/docs/scripting-manual/nui-development/nui-callbacks/).
It is not a Cfx runtime: port `fxmanifest.lua` into `resource.toml`,
replace unsupported game natives/APIs, and prefer resource-relative callback URLs.
The HTTPS callback URL based on `GetParentResourceName()` also works with
`fetch`. Native Cfx resource URLs and XMLHttpRequest POST are not ported.
Neither in-world DUI textures, a Cfx loading screen, nor the FiveM C#/JS game
script runtimes are included. Browser-side JavaScript is supported.

## The built-in server browser
F7 opens the full-screen directory and first-join name setup in windowed or
borderless mode. Search names/tags, filter Story or Free Roam, and sort by
population or name. Joins still go through the certificate-pinned native client.
A mode change needs separate confirmation and applies on the next game launch.

Choose **Classic view** or type F8 `menu classic` to fall back to the native
menu. If the browser cannot initialize, the classic view is automatic. To
always use the classic view, put an empty `no-nui-browser.txt` in SixM's mod data
folder. Ctrl+Shift+F8 releases the browser if it is holding input.
SixM preloads the built-in browser as a hidden, unfocused pane, so it stays
ready for F7 during play. To avoid the idle WebView process and use the shorter
warm-reopen window instead, put an empty no-nui-preload.txt in SixM's mod data folder.

## Shared shell for built-in menus

The browser, welcome screen, and Player Guide use one HTML shell. A new screen
declares a data-menu-screen name; designate its initial keyboard target with
data-menu-focus. Load menu-kit.css and menu-kit.js before your screen scripts.
Use SixMMenu.createShell(root) with setBase for authoritative screens and push
and back for temporary pages. Back restores the control that opened the page.
Native SixM still owns focus capture; opening a subpage does not reacquire it.

Use SixMMenu.createActions for bounded route names and serialized callbacks.
Call reset when parking a page, so a late result cannot overwrite a reopened
screen. Keep gameplay actions in the native route allowlist. Share only
presentational state through the browser. assets.rs is the trusted bundle
allowlist for both built-in browser backends. Resource NUI APIs are unchanged.

In F7, Guide or controller Y opens the Player Guide. Esc or controller
B returns to the previous page without discarding an unfinished name or filter.
The normal F7 binding or close button closes the whole menu. Classic remains
available if the browser is unavailable. The F8 console is unchanged.

## Author a mod menu in Luau

Use [examples/nui_mod_menu](examples/nui_mod_menu), a regular client resource.
It includes a Lua menu builder, one generic browser UI, and a /modmenu example.
Define pages and rows in client.luau: buttons, toggles, choices, and submenus.
Handlers can return a success or error reason; the builder validates the active
page, row ID, revision and option value before calling the handler. No HTML or
JavaScript edits are needed unless you want a different theme or renderer.


### Controller navigation

SixM sends a message of shape { type: "sixm-controller", action: "up" } only
to the ready, foreground NUI pane with keyboard focus. Directions come from
D-pad or left stick; actions are up/down/left/right, accept (A), back (B),
secondary (X), and tertiary (Y). The shared SixMPad.bind(element, options)
helper handles focus, buttons, selects and text fields; pass a back callback
or a handle(action, activeElement) function that returns true if handled.
The helper never grants game-focus or network privileges. Use SetNuiFocus
as before and do not set keep-input for modal menus.

Built-in shortcuts: RB + D-pad Up for the directory, LB + D-pad Left for
the spawn menu, LB + D-pad Right for server chat. On a focused text field
press A to open the controller keyboard. In chat, X sends. F8 remains the
native keyboard recovery console. Keyboard and mouse still work.

Luau resources can use input.pad_pressed("lb+left") or input.pad_pressed("a") for local shortcuts. Check this function exists if supporting older clients.

### Personal controls

Use /rebinds from SixM chat, or rebinds in the native SixM console.
Click a shortcut's or menu action's key and press the one you want, or choose a
controller button/chord from its list. It is saved at once; if something else
had that key, the two swap. Changes are local to your SixM installation, and the
server is not sent your profile. Reset defaults brings the original controls back.
SixM does not change the base game's driving or movement bindings. Standard
text-entry keys, the left stick for menu navigation and Ctrl+Shift+F8 recovery
remain available. Editable controls apply to SixM's supplied UI and server
resources; third-party scripts can opt in via input.action_pressed(action).

### F8 console

F8 paints the regular SixM console across the top quarter of the game window.
Input and command execution still run in the native console. Page Up and Page
Down scroll back; Up and Down recall commands. Esc closes. Ctrl+Shift+F8 opens
the native recovery panel without needing the browser. You can place
no-nui-console.txt in SixM's data directory to always use the native panel.
