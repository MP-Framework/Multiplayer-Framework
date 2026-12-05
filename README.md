# larp (Community Enhanced Fork)

A modified version of [VIctory](https://github.com/Marvisak/VIctory), a
compatibility layer that runs an Xbox Series title natively on Windows from
files the user supplies.

**This repository contains no game files, code or assets.** You need your own
copy of the game. It is not affiliated with or endorsed by the game's
developer or publisher.

---

## Original Stock Source vs. Enhanced Fork

Both the **untouched original `larp` release source (`1c2a608`)** and our **enhanced fork** are preserved in this repository:

| Version | Branch / Tag | Direct Source ZIP |
|---|---|---|
| **Original Stock `larp` (`1c2a608`)** | [`stock-original`](https://github.com/gamingwithhomie/larp/tree/stock-original) / [`v1c2a608-stock-original`](https://github.com/gamingwithhomie/larp/releases/tag/v1c2a608-stock-original) | [Download Stock Source (.zip)](https://github.com/gamingwithhomie/larp/archive/refs/tags/v1c2a608-stock-original.zip) |
| **Enhanced Fork (Latest)** | [`main`](https://github.com/gamingwithhomie/larp/tree/main) / [Releases](https://github.com/gamingwithhomie/larp/releases) | [Download Enhanced Source (.zip)](https://github.com/gamingwithhomie/larp/archive/refs/heads/main.zip) |

---

## What's Added in This Fork

Features ported from **Darner** (GPL-3.0-or-later) and community patches into `larp.exe`:

- **Native DualSense / DualSense Edge / DualShock 4 HID** (USB & Bluetooth) with rumble, lightbar (`LARP_DS_LIGHTBAR=RRGGBB|off`), **adaptive triggers** (`LARP_DS_TRIGGERS=1`), and trigger rumble (`LARP_DS_TRIGGER_RUMBLE=1`).
- **Full Mouse & Keyboard Support (`LARP_CONTROLS=auto|mnk|pad`)**:
  - Raw Input (`WM_INPUT`) mouse look, LMB/RMB triggers, MMB/XButton1/XButton2, scroll-wheel cycling (`LARP_WHEEL_SCROLL_INVERT=1`), mouse sensitivity (`LARP_MOUSE_SENS=1.0`), Y-invert (`LARP_MOUSE_INVERT_Y=1`), vehicle auto-center toggle (`LARP_VEHICLE_AUTO_CENTER=0`), and custom keybinds via `controls.ini`.
- **Display Mode, Refresh Rate & Dark Title Bar**:
  - `LARP_DISPLAY_MODE=borderless|fullscreen|windowed`, `LARP_DISPLAY_REFRESH=<Hz>`, and `LARP_DARK_TITLE=auto|1|0` (Windows 11 dark title bar).
- **Startup Hardware & Driver Advisor**:
  - Automatically warns on launch if NVIDIA's shader heap (`0x001ABC0F`) is still at 512 MiB or if desktop RAM is running below SMBIOS rated speed (XMP/EXPO off). Set `LARP_NO_ADVISOR=1` to silence.
- **One-Click Bug Report Packager (`larp zip-logs`)**:
  - Bundles `play.log`, `crashes.log`, `options.ini`, `controls.ini`, and `settings.ini` into a `.zip` with the Windows username stripped out.
- **DirectStorage & Shader Preload Tuning**:
  - `LARP_DSTORAGE_WORKERS=<1..64>` and `LARP_DSTORAGE_STAGING_MB=<16..512>` for faster NVMe world streaming.
  - `LARP_PRELOAD_THREADS=low|medium|high|max|<N>` to control shader compilation CPU load (already-compiled pipeline blobs on disk are automatically skipped/resumed).
- **PlayStation & Keyboard Button Prompts** (`LARP_PROMPTS=auto|playstation|keys|xbox`):
  - `auto` (default): automatically shows PlayStation symbols (Cross / Circle / Square / Triangle / L1–R2 / Touchpad) when a DualSense or DS4 is connected.
  - `keys` / `keyboard`: shows PC keyboard key caps.
  - `xbox`: keeps stock Xbox prompts.
- **Auto NVIDIA Shader Heap Fix (`larp nv-profile`)**:
  - Sets NVIDIA driver key `0x001ABC0F` to `1024` or `2048` MiB without needing NVIDIA Profile Inspector manually — prevents `0x887A0005` (`-2005270523`) Device Lost crashes.
  - Usage (from an Administrator terminal):
    ```powershell
    larp.exe nv-profile              # check current status
    larp.exe nv-profile --mb 2048    # set 2 GiB shader heap
    larp.exe nv-profile --remove     # remove profile
    ```
- **MFGUnlocker Support (`LARP_MFG_UNLOCKER=1` / `LARP_MFG_UNLOCKER_DLL`)**:
  - Loads MFG Unlocker (`winmm.dll`) before D3D12 / NGX initialization, unlocking **DLSS Frame Generation / Multi-Frame Gen** on RTX 30-series GPUs.
  - Searches `<larp>\mfg\winmm.dll`, `<larp>\bin\mfg\winmm.dll`, `%LOCALAPPDATA%\larp\mfg\winmm.dll`, and `%LOCALAPPDATA%\darner\mfg\winmm.dll`.
- **Built-in `mods\` DLL/ASI Loader + Z-ROX Controller Hold (`LARP_TRAINER=1`)**:
  - Automatically loads `.dll` and `.asi` mods from `<larp>\mods\`, `<larp>\bin\mods\`, and `%LOCALAPPDATA%\larp\mods\` (set `LARP_NO_MODS=1` to disable).
  - `LARP_TRAINER=1` maps the shared Z-ROX controller hold page (`0x5A52_4F58_0000`) so navigating the Z-ROX mod menu with a controller does not trigger in-game actions.
- **AMD `amdxc64` Breakable-Glass Crash Fix**:
  - Automatically skips the breakable-glass alpha prepass pixel shader (`cad3ecfdcdcf2a7d`) on AMD GPUs (`VendorId 0x1002`) to prevent `amdxc64.dll` shader compiler crashes on RX 9060 XT / 9070 XT. Set `LARP_AMD_GLASS_PREPASS=1` to override, or `LARP_LEAVE_OUT=<hash>[,...]` to skip custom shader hashes.
- **Live Exposure / Brightness Slider (`LARP_EXPOSURE` + `F10` Menu)**:
  - Adjust picture brightness from `-2.0` to `+2.0` EV live in the `F10` overlay menu or via `settings.ini` / `LARP_EXPOSURE`, without restarting.
- **HDR10 Output (`LARP_HDR=1`)**:
  - Queries Windows HDR display luminance via `IDXGIOutput6` and presents in `DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020`. Optional overrides: `LARP_HDR_MAX_NITS` and `LARP_HDR_PAPER_WHITE` (80–500 nits, default 150).
- **Multi-Language Support (`LARP_LANGUAGE` / `--lang` / `F10` Menu)**:
  - Bundled translations for English (`en`), German (`de`), French (`fr`), Polish (`pl`), Turkish (`tr`), Simplified Chinese (`zh-CN`), and Traditional Chinese (`zh-TW`) with automatic OS language detection, Unicode/CJK overlay rendering, and live switching from the `F10` settings menu.

---

## Credits

- **[VIctory](https://github.com/Marvisak/VIctory)** by Marvisak and its
  contributors is the base of everything here. Licensed GPL-3.0-or-later; so
  is this fork.
- **[Darner](https://github.com/tyr0nsur/Darner)** and its contributors
  (GPL-3.0-or-later) for DualSense HID, button prompts, `nv-profile`, HDR10,
  exposure, AMD `amdxc64` workaround, and Z-ROX controller hold.
- **[XCL](https://github.com/ivall/xcl)** by ivall and its contributors
  (GPL-2.0-only) was used as a reference for how the same title behaves under
  another layer. Fixes inspired by it were written anew in VIctory's code.

## Building

Requirements: Windows 10/11 x64, Rust (1.98+ or latest `stable`), a
C++17 compiler, and `dxc` (the one `DXC` names, else the newest of the Windows
Kits, else `dxc` on the path).

```powershell
$env:RUSTUP_TOOLCHAIN = 'stable'
cargo build --release -p larp
target\release\larp.exe run <game dir>\<the title's exe> --execute
```

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
