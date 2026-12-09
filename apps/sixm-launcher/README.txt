SixM Launcher | Windows x64

1. Extract the entire ZIP. Keep launcher.bat and sixm-launcher.exe together.
2. Close LARP if it is running, then double-click launcher.bat.
3. If the game/runner cannot be found, paste the full paths when prompted.
   To pick different paths later, run launcher.bat --setup.

Use your existing, compatible larp.exe runner and legally owned local game files.
The launcher checks Americas Launcher's config and installed runner paths, reuses
LARP's mods/data/cache paths, and installs the latest signed SixM DLL. It will
not install into a different runner, download game files, or change saves or
shader cache. No admin permission is needed for a per-user installation.

launcher.bat --check           Show paths without installing or launching.
launcher.bat --install-only    Install/update SixM without launching the game.
launcher.bat --setup           Enter and save a different LARP/game selection.
launcher.bat --profile FILE    Use an explicit SixM launcher profile (advanced).

Profile JSON supports larp and game (absolute exe paths), and optional absolute
local_app_data, mods, data and cache directory overrides. Use this for isolated
save profiles or a warm cache that isn't part of your regular Americas setup.
The current sixm.dll is backed up as sixm.dll.before-launcher.bak when it changes.
