# Updates, and turning them off

SixM updates itself. About once a minute, and at load, the mod asks the latest GitHub release for a
newer `sixm.dll` that is signed with the release key. A good one is written over the `sixm.dll` in the
mods folder, and the host reloads it as it does any changed mod. An automatic install waits while you
are connected to a server. It also waits until the screen has faded in and the mod has been loaded for more than a minute.

## In the game (F9 console)

| Command | What it does |
|---|---|
| `update check` | Requests a check, not a manual install. Automatic updates still apply. |
| `update now` | Requests installation of a verified build, even while connected. Disconnect first to avoid a reload during play. |

## Turning automatic updates off

Create a file named `no-update.txt` in the mod's data folder (the folder the host gives SixM for its
saved settings; it sits beside the `larp_freemode` folder if you have one). Its contents don't matter.
Delete it to turn updates on again. With it present the mod says "updates are off (no-update.txt)".

This is meant for loaders and launchers that pin each mod by checksum: they can write the file when they
install SixM so a pinned set of files stays the same.

## Settings that loaders can use

| Variable | Effect |
|---|---|
| `LARP_MODS` | The folder holding `sixm.dll`. The updater writes the new file here. A bridge host sets it to the mod's own folder. |
| `LARP_SIXM_UPDATE` | Where to look for releases, in place of the default. |
| `LARP_SIXM_UPDATE_EVERY` | Seconds between checks, in place of the normal 45 to 75. |

## What an update does not do

The [updater](../mods/sixm/src/update.rs) checks the signature before installation. This page is about
the player's mod; a server host updates the server by downloading the new `sixm-server` zip from the release.
