# Same-window SixM NUI proof of concept

The optional composition path binds a WebView2 visual to a same-process HWND.
It does not change the LARP renderer or render into its D3D12 backbuffer. The
existing helper cannot bind directly to another process's HWND.

Run on Windows with an installed WebView2 Runtime:
```powershell
cargo run --locked --offline -p sixm-nui-host --example composition_smoke
```

The smoke test owns a hidden top-level test window. It uses the actual SixM
directory's HTML, CSS, JavaScript and local backdrop, loads the existing callback
bridge, sends a directory model and proves a routed WebView2 click reaches the
existing close callback. It closes and detaches the visual afterward. No graphics
capture, live game attachment, real server join or live installation is performed.

This is not wired to F7. Before switching the shipped browser, the same-process
integration must preserve the mod's input capture, resize/DPI and foreground
behavior and shut down the WebView COM callbacks safely across mod unload.
The current helper and Classic remain unchanged.
