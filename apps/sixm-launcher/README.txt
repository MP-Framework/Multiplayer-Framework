SIXM FOR WINDOWS | FIRST-TIME INSTALL
====================================

SixM is a mod, not the game. Before you start, make sure your compatible
LARP runner can launch your own local game files. The SixM launcher does
not install LARP or download the game.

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

NEXT TIME
---------
Use the same launcher.bat to play. It checks for the latest signed SixM
build before starting. You don't need to download a new ZIP every time.
Your existing saves and shader cache are left alone.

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
- To check the selected paths without installing or playing, run
  launcher.bat --check from that same command window.

MANUAL MOD ZIP (IF YOU ALREADY KNOW YOUR MODS FOLDER)
----------------------------------------------------
If your ZIP contains sixm.dll instead of launcher.bat, that's the manual
package. With the game closed, back up your old sixm.dll if you have one,
then copy the new sixm.dll into the mods folder used by your LARP runner.
Don't copy the entire extracted folder. Launch with that same runner
with mods enabled and press F7. A plain LARP launch may ignore the folder
unless LARP_MODS is set. If unsure, use the SixM launcher above.

Official releases: https://github.com/traidy2222/sixm/releases
