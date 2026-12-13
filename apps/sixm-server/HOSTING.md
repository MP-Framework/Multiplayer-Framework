# Hosting a sixm server

A sixm server is one program, `sixm-server.exe`. It needs no game, no GPU
and no account: a spare PC or a small Windows VPS will do. Players join it
from their game with sixm.

## 1. Start it

Download `sixm-server-p<N>.zip` from the
[releases](https://github.com/traidy2222/sixm/releases/latest), unzip it into
a folder of its own and double-click `start.bat`. The first start asks two
things:

```
Who should be able to join your server?

  1  home      - you, and people in your home
  2  friends   - people you send an invite code to
  3  everyone  - anyone: it goes on the public server list

1, 2 or 3 [1]: 2
Its name [my sixm server]: Beach Hangout
```

That is all. **You need no tunnel, proxy or domain, and nothing to set on your
router.** If people outside may not get in all the same, the server says so and
what to do (part 3).

Windows may ask whether to let the server through the firewall: **allow it**,
on private and public networks. Without that no one else gets in.

Only have `sixm-server.exe`? Put it in a folder of its own and double-click
it: it asks the same and writes the rest.

The window is the server's **console**: type `help` there. Close the window
or press Ctrl+C to stop it.

The folder then holds:

```
sixm-server/
  sixm-server.exe
  start.bat         # starts the server in a window
  server.toml       # the settings (made at the first start)
  admins.txt        # who may run admin commands
  resources/        # what makes your server's game: the chat and more
  sixm-server.key   # the server's identity, with sixm-server.cert
  HOSTING.md        # this file
```

Keep the `.key` and `.cert` files (back them up): players' games and the list
know your server by them. Don't share them.

`server.toml` has the rest: the player limit, the time of day, the weather. A
setting can also be given as a flag (`sixm-server --max-players 10`), and a
flag wins over the file; `sixm-server --help` lists them.

## 2. Who can join

Type one of these into the running server; it changes at once and is kept in
`server.toml`:

| | |
|---|---|
| `who home` | you, and people in your home |
| `who friends` | also whoever you send your invite code to: `invite` shows it |
| `who everyone` | also anyone: it is on the public server list |
| `who` | who can join now, and what is in the way if something is |

**You, and people in your home,** always find it under **F8** in the game,
marked "your network", on the list or not. Your internet address often doesn't
work from inside your own home; the game knows, and joins directly.

**Friends elsewhere:** type `invite` and send them the line it shows, such as
`connect sixm-k3f9-x2mq-7hpa`. They type it into the F9 console in the game.
The code stays the same for as long as you keep the server's `.cert` file, also
when your internet address changes, and it holds no address. Anyone who has it
can join, so send it to people you want there.

**Everyone:** the list is under F8 in every game and at
<https://sixm-servers.vercel.app>. It gives players the address your server is
reached at. How it looks there is in `server.toml`:

```toml
who = "everyone"

[list]
name = "Beach Hangout"
description = "Chill free roam, EU"
tags = ["eu", "chill"]
story = true      # listed twice: "(free roam)" and "(story mode)"
```

## 3. How players get in, and when they can't

A home router lets no one in from outside on its own. The server gets players
in two ways, by itself, and either is enough:

1. It asks the router to open the port (UPnP, as game consoles do), and closes
   it again when it stops.
2. Where the router won't, the public sixm server introduces each player to
   you: it tells your server and their game where the other is, both write to
   each other at the same moment, and both routers then let them through. The
   game connects to your server **directly**; the public one carries none of the
   play, and can't stand in for yours (games check your certificate).

For this your server asks a STUN server (Cloudflare's, then Google's) which
address it has outside, as voice chats do, and gives that address to the public
sixm server, which gives it to a player who asks for yours. With `who home`
none of this happens.

`who` says what is in the way, if something is:

- **A strict network, or a shared address** (some mobile and office internet
  providers): the second way fails when both sides are strict. Turn on **UPnP**
  in your router's settings, or forward **UDP** (not TCP) port 30120 to this PC
  there. If your provider puts several homes behind one address, ask them for a
  public IPv4 address; many give one for free.
- **If neither helps,** a UDP tunnel such as playit.gg's still does: make one to
  `127.0.0.1:30120`, and put the address it gives you into `server.toml`, under
  `[list]`: `public = "something.at.ply.gg:12345"`. (Cloudflare's tunnels don't
  carry games' UDP, and a domain doesn't help here.)
- **All is well there, and still no one gets in:** Windows' firewall. Open
  "Allow an app through Windows Firewall" and tick both boxes for
  `sixm-server.exe`.
- **Only some friends can't:** their sixm must be build 172 or newer.

On a rented server (a VPS) there is no router to ask: set `open_port = false`
and let UDP 30120 through its firewall.

## 4. How players join

In the game, with sixm loaded: **F8**, and pick a server. Or in the F9
console, `connect` with an invite code (`connect sixm-k3f9-x2mq-7hpa`) or an
address (`connect 1.2.3.4:30120`).

From the website: the **Join** button opens the game, once a player has run
`sixm-server links install` once.

### Optional first-join setup

Use a server and client that support first-join onboarding. Set
\`first_join = true\` at the top level of \`server.toml\` (before \`[list]\`), or
pass \`--first-join\` to the server. It is off by default. Listed servers
advertise the setup in both Free Roam and Story Mode. Updated clients show
the welcome card and starter commands in the F8 browser. Players who join
directly can set a name with \`name <name>\` in F9 and reconnect if refused.

Names are checked on the server, case-insensitively across both modes.
A name stays claimed by the player's verified installation identity after
they leave. Successfully joining with a different valid, available name
releases their old name. Players still using a default name must pick one
before joining, so announce that change before enabling this on a public
server.

Back up the registry next to the server identity files (normally
\`sixm-server.character-names.json\`). It's server-only data; don't publish
or share it. A missing registry starts empty. An unreadable or corrupt
existing registry stops startup, and failed writes refuse the join rather
than silently losing a claim. Test with a separate local server folder
before enabling this on your live server.

## 5. Admins

An admin may run the restricted commands (such as `/say`, or any your
resources make restricted). With the player in the server, type into the
console:

```
players               # who is in: #1 alice, #2 bob ...
admin add alice       # or: admin add #1
admin                 # the admins, and who of them is in
admin remove alice
```

`admin add` saves the player's key in `admins.txt`, so they stay an admin
across restarts and name changes. The console itself can always run
everything.

## 6. The console

| | |
|---|---|
| `who`, `who home`, `who friends`, `who everyone` | who can join |
| `invite` | the line to send a friend |
| `players` | who is in |
| `admin`, `admin add <player>`, `admin remove <player>` | admins |
| `time 18:30`, `weather rain` (fades in over 30 s), `weather instant rain`, `weather none`, `ambient on\|off`, `world` | the world |
| `objects`, `remove <id>` | the shared cars and objects |
| `resources` | the resources and whether they run |
| `start <name>`, `stop <name>`, `restart <name>`, `refresh` | run them; `restart` after editing one sends players the new version at once; `refresh` looks for new folders |
| anything else | a resource's command, as the console: `say hello` (the chat's) |

## 7. Your own resources

A resource is a folder in `resources/`: a small `resource.toml` and Luau
scripts. Server scripts run on the server; client scripts are sent to every
player who joins and run in their game. Chat is one, and the place to start
from: copy `resources/chat` to `resources/mychat` and change it. Then in the
console: `stop chat`, `refresh`, `start mychat` (two chats would both
answer `/me`). Set `autostart = false` in the old one's `resource.toml`, so it
doesn't start again with the server.

A new server has these:

| | |
|---|---|
| `chat`, `voice`, `roster` | text chat, nearby voice, the player list (with a button to mute a player) |
| `car`, `peds` | `/car` and `/dv`; the spawn menu (F3 or `/ped`) |
| `playerblips` | nearby players on the radar and map (`/blips on\|off`) |
| `save` | players come back where they left, as the ped they were |
| `traffic` | players near each other see the same moving cars |
| `bug`, `crash`, `flight`, `stats` | `/bug`, and crash and stutter reports, into the server's log |

To turn one off for good, set `autostart = false` in its `resource.toml`.
Deleting its folder works too, but `sixm-server init` (which Docker runs at
each start) puts a missing default one back.

`resources/README.md` describes everything scripts can do. Scripts run in a
sandbox (no files, no network, time and memory limits), so a server's
resources can't harm its players' PCs.

## 8. Versions

A server and the games joining it must run the same sixm protocol. A game of
another version is refused with the reason: "your sixm is older ... update
sixm", or "this server runs an older sixm ... it needs updating". The list
shows a server of another version as such.

Within that protocol, `min_build` defaults to the build shipped with the
server. Leave it out to follow updates, set it lower to welcome older games,
or set `min_build = 0` to turn this check off. Higher settings are capped at
the server's build.

By default `old_builds = "warn"` lets older games in with one private update
message (F9, also in chat if running). Set `old_builds = "refuse"` to show
the same advice and turn them away before loading anything. Set these before
`[list]`, or use `--min-build` and `--old-builds`. Missing builds count as
old, including tools; `sixm-server bot` reports its own release. Builds are
self-reported, not proof of who is joining.

Building a release? Raise `larp_net::BUILD` with the mod's `update::BUILD`.
The mod tests fail if the numbers differ.

To update: stop the server, replace `sixm-server.exe` with the new one, and
start it again. Keep `server.toml`, `admins.txt`, the key and certificate,
and your own resources. Then run `sixm-server init` in its folder: it adds the
default resources the server doesn't have yet and changes none of your files.
Look at the new package's `resources/chat` for changes to the chat, if you
changed your copy.

## 9. On Linux, in Docker

`apps/sixm-server/docker/` builds the server for Linux and runs it in a
container: for a rented server or a box that is always on. From the
repository's root, on the machine that will run it:

```
git clone https://github.com/traidy2222/sixm.git && cd sixm
mkdir -p apps/sixm-server/docker/data
sudo chown 10001:10001 apps/sixm-server/docker/data   # the container's user
docker compose -f apps/sixm-server/docker/compose.yml up -d --build
```

The first build takes some minutes. The first start writes `server.toml`,
`admins.txt` and the resources into `apps/sixm-server/docker/data/`: change
`who` and the `[list]` part there (a rented server has no router to ask, so
set `open_port = false`), then
`docker compose -f apps/sixm-server/docker/compose.yml restart -t 15`. Let UDP 30120
through the machine's firewall (`sudo ufw allow 30120/udp`, and any firewall
in your provider's panel).

| | |
|---|---|
| `docker attach sixm-server` | the console (`who`, `invite`, `players`, `admin add`): leave it with Ctrl+P then Ctrl+Q. Ctrl+C there stops the server, but `restart: unless-stopped` starts it again straight away |
| `docker logs -f sixm-server` | what it says |
| `docker compose -f apps/sixm-server/docker/compose.yml restart -t 15` | restart it; it gets 15 s to leave the list cleanly |
| `docker compose -f apps/sixm-server/docker/compose.yml stop` | stop it until you start it again (`... start`), also after a reboot |
| `git pull`, then the `up -d --build` line again | update it; `data/` is kept |

Every start runs `sixm-server init`, which only writes files that are
missing: your edited `server.toml`, `admins.txt` and resources are kept. The
server makes its key and certificate (`sixm-server.key`, `sixm-server.cert`)
in `data/` on its first start and reuses them after. Keep `data/` backed up:
the key and certificate are your server's identity.

## Troubleshooting

- **People outside can't join:** part 3.
- **"UDP port 30120 is in use":** another server runs on this PC; this one
  takes the next free port by itself.
- **`not listed:`** the reason follows. The list only takes servers whose
  heartbeats it can trust (signed by the key).
- **A resource didn't start:** the console says why (a script error, with its
  line). Fix it and `restart <name>`.
- **A misspelt setting:** the server refuses to start and names it.
