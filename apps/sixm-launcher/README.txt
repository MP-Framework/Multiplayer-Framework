SIXM FOR WINDOWS | FIRST-TIME INSTALL
====================================

SixM is a mod, not the game. Before you start, make sure your compatible
LARP runner can launch your own local game files. The SixM launcher includes
the host bridge, installs both required DLLs automatically, and does not
install LARP or download the game. No separate host download is needed.

1. On GitHub Releases, download SixM-Windows-Launcher.zip from Assets.
   Do not download "Source code (zip)" or the server ZIP to play.
2. In Downloads, right-click the ZIP and choose Extract All. Open the
   extracted folder. Keep launcher.bat and sixm-launcher.exe together.
3. Close the game and LARP if either is open. Double-click launcher.bat
   from the extracted folder. Leave the command window open while it
   downloads, verifies and installs SixM.
4. If asked for the runner, paste the full path to larp.exe and press
   Enter. If asked for the game, paste the full path to
   game_scarlett_master.exe and press Enter. Pick the actual files, not
   folders or shortcuts. In File Explorer, right-click the file and
   select Copy as path if you're not sure what to paste.
5. Once in the game, press F7 to open the SixM server browser. Pick
   Free Roam or Story Mode and choose Join. If asked, enter a character
   name and follow the on-screen setup.
   On Neo, new profiles use Home because Neo already uses F7 for its camera.
   Existing custom bindings are preserved.

NEXT TIME
---------
Use the same launcher.bat to play. It checks for the latest signed SixM
build before starting. You don't need to download a new ZIP every time.
Your existing saves and shader cache are left alone.
Neo defaults to its own installation's data/cache and an isolated SixM
profile. Explicit custom profile paths remain in effect. Do not point Neo
at the regular Larp shader cache: their cache formats differ.

The host is embedded in sixm-launcher.exe and verified before installation.
The launcher installs it where the runner's native DLL loader scans, repairs
an earlier duplicate that would hide it, and backs up changed files. The
SixM client remains in the Mods folder printed by the launcher. No runner
executable is patched. Runners that already supply SixM's complete API can
initialize the client themselves.

ADDING EXTRA LARP MODS
---------------------
Double-click Open Mods Folder.bat (or run launcher.bat --open-mods).
Copy trusted, compatible LARP mod DLLs directly into the folder that opens,
next to sixm.dll. Don't put ZIPs or nested mod folders there. Then run
launcher.bat again with the game closed. It enables that folder for LARP.
If you use a custom profile, pass the same --profile to both commands.
To use your own folder for a launch, pass --mods-dir "C:\path\to\mods"
to both commands. This doesn't move your existing mods or change saves.

IF IT DOESN'T WORK
------------------
- "Extract the full ZIP": use Extract All first; don't run it from the ZIP.
- "Close LARP": close the game and runner before trying again.
- Wrong game or runner: open the extracted folder in File Explorer,
  type cmd in the address bar, press Enter, then run launcher.bat --setup.
- No F7 menu: confirm the game started from launcher.bat and check the
  command window for a path, download or installation error.
- The printed startup log (sixm-host.log) reports missing clients,
  unsupported title builds and initialization failures. A port must have
  native DLL loading or the complete SixM mod API. Ports with a different
  title-image/TLS loader require additional integration. Startup loading has
  been checked on stock Larp 1.3.0 and Neo Test 5; in-game menu behavior on
  these stock ports remains unverified. The original API-enabled SixM runner
  continues to use its existing client initialization path.
- To check the selected paths without installing or playing, run
  launcher.bat --check from that same command window.

MANUAL MOD ZIP (IF YOU ALREADY KNOW YOUR MODS FOLDER)
----------------------------------------------------
The current manual package contains BOTH sixm_host.dll and sixm.dll.
With the game closed, back up old copies and copy both DLLs directly into
the runner's scanned mods folder, typically the mods folder beside larp.exe.
Keep one active host copy; an older copy in an earlier scanned folder can
hide the new one. Restart with mods enabled. API-enabled custom runners
must use that same folder as LARP_MODS. If unsure, use the launcher above.

BUILDING THE LAUNCHER
---------------------
Run tools/build_launcher.ps1 in an MSVC developer shell. It fetches and
hash-checks the pinned host, or accepts -HostDll for an existing verified
build (-Offline avoids downloads). Release builds require an embedded host;
the packaging script verifies it. apps/sixm-launcher/host-source.json links
the exact host source commit. No host binaries are stored in Git.

Official releases: https://github.com/traidy2222/sixm/releases
