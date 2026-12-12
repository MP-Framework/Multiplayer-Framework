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
  2  friends   - people you send the address to
  3  everyone  - anyone: it goes on the public server list

1, 2 or 3 [1]: 2
Its name [my sixm server]: Beach Hangout
```

That is all. For `friends` and `everyone` the server asks your router to let
players in (UPnP, as game consoles do), and closes the port again when it
stops. **Where the router allows that, you need no tunnel, proxy or domain,
and nothing to set on the router.** Where it doesn't, the server says so and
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
| `who friends` | also whoever you send the address to: `invite` shows the line |
| `who everyone` | also anyone: it is on the public server list |
| `who` | who can join now, and what is in the way if something is |

**You, and people in your home,** always find it under **F7** in the game,
marked "your network", on the list or not. Your internet address often doesn't
work from inside your own home; the game knows, and joins directly.

**Friends elsewhere:** type `invite` and send them the line it shows
(`connect 1.2.3.4:30120`). They type it into the F8 console in the game. It
holds your internet address, so send it to people you trust, and don't type
`invite` while you stream.

**Everyone:** the list is under F7 in every game and at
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

## 3. When people outside can't join

`who` says what is in the way:

- **Your router doesn't open ports by itself.** Turn on **UPnP** in the
  router's settings; the server tries again every minute. Or forward the port
  there yourself: **UDP** (not TCP) 30120, to this PC.
- **A shared address.** Some internet providers (mobile ones, often) put
  several homes behind one address, and nothing on your side can let people in.
  Ask them for a public IPv4 address; many give one for free. Otherwise this
  is the one case for a tunnel: a UDP tunnel, such as playit.gg's, to
  `127.0.0.1:30120`. Put the address it gives you into `server.toml`, under
  `[list]`: `public = "something.at.ply.gg:12345"`. (Cloudflare's tunnels
  don't carry games' UDP, and a domain doesn't help here.)
- **All is well there, and still no one gets in:** Windows' firewall. Open
  "Allow an app through Windows Firewall" and tick both boxes for
  `sixm-server.exe`.

On a rented server (a VPS) there is no router to ask: set `open_port = false`
and let UDP 30120 through its firewall.

## 4. How players join

In the game, with sixm loaded: **F7**, and pick a server. Or in the F8
console, `connect 1.2.3.4:30120` or `connect something.at.ply.gg:12345`.

From the website: the **Join** button opens the game, once a player has run
`sixm-server links install` once.

### Optional first-join setup

Use a server and client that support first-join onboarding. Set
\`first_join = true\` at the top level of \`server.toml\` (before \`[list]\`), or
pass \`--first-join\` to the server. It is off by default. Listed servers
advertise the setup in both Free Roam and Story Mode. Updated clients show
the welcome card and starter commands in the F7 browser. Players who join
directly can set a name with \`name <name>\` in F8 and reconnect if refused.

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
| `time 18:30`, `weather rain`, `weather none`, `ambient on\|off`, `world` | the world |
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
answer `/me`). Set `autostart = false` in the old one's `resource.toml`, or
delete its folder, so it doesn't start again with the server.

`resources/README.md` describes everything scripts can do. Scripts run in a
sandbox (no files, no network, time and memory limits), so a server's
resources can't harm its players' PCs.

## 8. Versions

A server and the games joining it must run the same sixm protocol. A game of
another version is refused with the reason: "your sixm is older ... update
sixm", or "this server runs an older sixm ... it needs updating". The list
shows a server of another version as such.

To update: stop the server, replace `sixm-server.exe` with the new one, and
start it again. Keep `server.toml`, `admins.txt`, the key and certificate,
and your own resources. Look at the new package's `resources/chat` for
changes to the chat, if you changed your copy.

## Troubleshooting

- **People outside can't join:** part 3.
- **"UDP port 30120 is in use":** another server runs on this PC; this one
  takes the next free port by itself.
- **`not listed:`** the reason follows. The list only takes servers whose
  heartbeats it can trust (signed by the key).
- **A resource didn't start:** the console says why (a script error, with its
  line). Fix it and `restart <name>`.
- **A misspelt setting:** the server refuses to start and names it.
