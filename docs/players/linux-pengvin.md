# MP Framework on Linux with PengVIn (experimental)

[PengVIn](https://github.com/LloydNicholson/PengVIn) runs the game natively on Linux (no Wine or Proton) and loads native
Linux mods. MP Framework ships a build for it: `mp-framework-pengvin-linux-x64.tar.gz` on the release page.

**This build has not been tried in the game yet.** It builds and passes its tests on Linux, but nobody on
the team has a PengVIn setup. If you do, please try it and tell us on the issue tracker or in the bug-reports
channel what happened (see [what to send](#what-to-send-us)). VODKA under Proton keeps working as before
([getting started](getting-started.md)); use that if you want the full game today.

## What works and what doesn't yet

| Works (built, not yet tried in the game) | Not on Linux yet |
|---|---|
| Joining a server, other players and their cars, chat, server scripts | The MP Framework menus and server browser (they draw through Direct3D) |
| Commands through the control file (below) | Voice chat |
| Keyboard and gamepad through PengVIn | Your own model files, crash places, Discord status |

## Install

1. In PengVIn's Launcher, open **Mods** and pick a mods folder if you have none (the default is
   `~/.local/share/PengVIn/mods`).
2. Unpack the download into that folder. You get a `mpframework` folder with `mod.toml`, `libsixm.so` and this
   guide as `README.md`:
   ```sh
   tar -xzf mp-framework-pengvin-linux-x64.tar.gz -C ~/.local/share/PengVIn/mods
   ```
3. In **Mods**, switch **MP Framework** on (new mods start off), then start the game. It needs the game at build
   1.0.2.1, the build PengVIn supports: on another build MP Framework does not start and says so in its log.

## Joining a server

The menus are not drawn on Linux yet, so you give MP Framework its commands through a file. Its folder is
`<mods folder>/.pengvin/data/mpframework/`. Once you are in the world, write a command into `sixm-control.txt`
there, the same commands as the console's ([all commands](commands.md)):

```sh
cd ~/.local/share/PengVIn/mods/.pengvin/data/mpframework
echo "sixm connect 203.0.113.5:30120" >> sixm-control.txt
```

MP Framework runs every line within a second and empties the file. Its answers go to `sixm-control.log` beside
it. `sixm servers` lists the servers, `sixm join <number>` joins one, and `sixm disconnect` leaves.

## If something goes wrong

- **Turn MP Framework off without uninstalling it:** start PengVIn with `SIXM_PENGVIN=0`, or switch the mod off in **Mods**.
- **It crashes as the world loads:** start with `SIXM_LINUX_PATCHES=0`. MP Framework then changes none of the
  game's code (some features stay off), which tells us whether a code change caused it.
- MP Framework's log is PengVIn's log for the mod: `<mods folder>/.pengvin/logs/mpframework.log`.

## What to send us

Your distribution and GPU, PengVIn's version, `mpframework.log`, `sixm-control.log`, and what you did. Remove
your name and addresses from the logs first. Don't send `sixm-control.txt` or anything else from the data
folder: it holds your MP Framework identity key.
