![MP Framework](docs/branding/banner.png)

# MP Framework

MP Framework is a multiplayer mod for PC runners. Join a server, see each other, drive, fight and talk together. Each server's game is made of **resources**: Luau scripts the server sends its players. So anyone can host a server and make their own game mode.

**⭐ Like MP Framework? Star it on GitHub** with the ⭐ Star button at the top of this page. Stars are how mod lists rank projects, so each one helps new players find us.

**Community:** [Get help or report a bug](https://github.com/MP-Framework/Multiplayer-Framework/issues).

MP Framework isn't tied to one runner. It loads into any runner with a mod loader; runners without a mod loader can't run it. No runner is part of this repository. MP Framework is independent and not affiliated with Rockstar Games, Take-Two Interactive or FiveM.

## Download and play

[Server browser](https://multiplayerframe.work/servers) · [Documentation](https://multiplayerframe.work/docs)

**Players: download [SixM-Windows-Launcher.zip](https://github.com/MP-Framework/Multiplayer-Framework/releases/latest/download/SixM-Windows-Launcher.zip).**

1. Close the game, extract the ZIP and double-click `launcher.bat`.
2. The launcher finds your runner, puts MP Framework where that runner loads mods from, and starts the game.
3. Press **F8** in the game and choose a server.

**By hand instead:** download [sixm-mod-p11.zip](https://github.com/MP-Framework/Multiplayer-Framework/releases/latest/download/sixm-mod-p11.zip) and copy **both** `sixm.dll` and `sixm_host.dll` into your runner's mods folder. Keep only one copy of each. Which folder each runner uses is in the [launcher guide](apps/sixm-launcher/README.txt).

`p11` is the network protocol: a game and a server must have the same one. After that MP Framework updates itself. New here? Read [getting started](docs/players/getting-started.md). Something doesn't work? See [troubleshooting](docs/players/troubleshooting.md).

## Platform support

This release targets Windows clients and Windows and Linux servers. The PS5 bridge remains source-only until it has been built and tested separately.

## What next?

| I want to | Start here |
|---|---|
| play | [Getting started](docs/players/getting-started.md), [playing together](docs/players/playing.md), [all commands](docs/players/commands.md), [what is sent about you](docs/players/privacy.md) |
| host a server | [Hosting guide](apps/sixm-server/HOSTING.md), with `sixm-server-p11.zip` from [Releases](https://github.com/MP-Framework/Multiplayer-Framework/releases/latest) |
| make mods | [Your first resource](docs/modding/README.md), [script reference](docs/modding/reference.md), [recipes](docs/modding/recipes.md), [porting a FiveM script](docs/modding/fivem.md) |
| work on MP Framework | [Contributing](CONTRIBUTING.md), [architecture](docs/dev/architecture.md), [building](docs/dev/building.md), [code map](docs/dev/code-map.md) |

**[All guides on one page](docs/README.md)**

## Development

Contributors used Claude Code and GPT coding agents to write and review parts of this project. The commit history includes session links and model credits. See [contributing](CONTRIBUTING.md) for testing and review guidance.

## Licence

MP Framework is a modified distribution licensed under [GPL-3.0-or-later](LICENSE). See the [third-party notices](docs/dev/attribution.md) and [credits](docs/CREDITS.md).
