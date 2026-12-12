# sixm resources

A sixm server's game is made of **resources**, as FiveM's is. A resource is a
folder here with a `resource.toml`. Its **server scripts** run on the server,
and its **client scripts** are sent to every player who joins and run in
their game. The chat is one of them ([`chat/`](chat)): change it, or replace
it with your own.

```
resources/
  chat/
    resource.toml
    server.luau     # who hears what, limits, commands
    client.luau     # the chat box in the game
```

```toml
description = "Text chat"
version = "1.0"
server_scripts = ["server.luau"]
client_scripts = ["client.luau"]
files = []          # more files for the client scripts (files.read)
autostart = true    # false: only with `start <name>` in the console
```

Scripts are **Luau** (Roblox's Lua, made to run code no one vetted). Every
resource runs in its own sandbox:
- no files, no network, no programs;
- a memory limit (64 MiB in a game, 256 MiB on the server);
- a time limit on every call (100 ms in a game, 500 ms on the server): a loop
  that never ends is stopped with an error.

A player's game keeps the client files by their hash, so a resource is only
downloaded again when it changes.

## The server's console

| | |
|---|---|
| `resources` | what is here and what runs |
| `start <name>` / `stop <name>` / `restart <name>` | a restart sends players the new client scripts at once |
| `refresh` | looks for new folders |
| anything else | a resource's command, as the console (id 0): `say hello` |

`resources` in `server.toml` sets the folder (default `resources`).
`admin add <player>` makes a player an admin, who may run commands
registered as `restricted` (kept in `admins.txt`). Hosting a server:
`HOSTING.md`.

## On both sides

| | |
|---|---|
| `print(...)` | to the server's console, or to the game's log and F8 console |
| `now()` | seconds since the resource started |
| `resource` | its name |
| `SERVER` / `CLIENT` | true on that side |
| `on(name, fn)` / `emit(name, ...)` | local events. On the server, `emit` reaches every resource after the running handler returns |
| `net.on(name, fn)` | an event from the other side. Only events a resource listens for are taken. On the server the handler gets the player's id first |
| `register_command(name, fn, {help=, restricted=})` | `/name` runs `fn(source, args, raw)`: `args` are the words after the name, `raw` is the whole line without the `/` |
| `set_timeout(ms, fn)`, `set_interval(ms, fn)`, `clear_timer(id)` | |
| `json.encode(v)`, `json.decode(s)` | |

Values crossing between the sides travel as JSON: tables, strings,
numbers, booleans. JSON's null is nil.

## The server's side

| | |
|---|---|
| `net.emit(target, name, ...)` | to player `target`'s client scripts; `-1` sends to everyone |
| `players()` | `{ {id, name, key, pos = {x, y, z}}, ... }`; `pos` is missing until a player's first state |
| `player(id)` | one, or nil |
| `notice(id, text)` | a line to one player from the server |
| `kick(id, reason)` | |
| `store.get(key)`, `store.set(key, value)` | kept between runs, in the resource's `store.json`; nil removes |
| `is_admin(id)` | the console (0) and `--admin` keys |
| `commands()` | every resource's commands: `{name, help, restricted, resource}` |
| `execute(line)` | runs a command as the console |
| `spawn_car(id, model)` | a shared car in front of player `id`, theirs to drive: `model` is the hash as a hex string. Gives the object's id, or nil |
| `remove_object(object)` | removes a shared object |
| `set_zone(id, n)` | moves a player to zone `n`, a separate copy of the world; `player(id).zone` is theirs |

Events: `player_joined(player)`, `player_left(player)`,
`resource_started(name)` (to the resource itself, when started or
restarted), `resource_stopping()`.

`impact(from, impact)` comes when player `from` hits, shoots or shoves an
entity someone else owns, before it reaches the owner. `impact` is a table:
`target` (`{player = id}` or `{object = id}`), `kind` (`"melee"`,
`"bullet"`, `"vehicle"`, `"push"`, `"explosion"`, `"other"`), `damage`,
`weapon` (a hash, 0 for none), `bone`, `at`, `impulse` and `ragdoll`. A
handler that returns `false` cancels it (no damage, no shove), as for
friendly fire or a safe zone:

```lua
on("impact", function(from, impact)
    if impact.target.player and in_safe_zone(impact.target.player) then
        return false
    end
end)
```

The server has checked it first: the target exists and `from` is near
enough for the kind (12 m on foot, 40 m for a vehicle, 300 m for a
bullet).

A command line from a player, typed in chat as `/name args`, runs the
command `name` of whichever resource has it, with the player as the source.
If no client script took it first, it goes to the server. A player who
sends too much (60 events or commands at once, then 20 a second) has the
rest dropped and is told.

## The game's side

| | |
|---|---|
| `net.emit(name, ...)` | to the server's scripts |
| `execute(line)` | a command line: a client resource's command runs here, anything else goes to the server |
| `ui.show(surface, columns, rows)` | a panel on `"left"` (a fifth of the way down) or `"hud"` (top right). Rows are `{band = "plain"\|"title"\|"selected"\|"rule"\|"head", spans = { {column, text, color} } }`; a color is `{r, g, b}` or `"text"`, `"heading"`, `"dim"`, `"value"`, `"good"`, `"warn"`, `"accent"`. The font draws ASCII; other characters show as a box |
| `ui.hide(surface)`, `ui.notify(text, ms)` | |
| `input.capture(on)` | the game gets no keys while on |
| `input.text(on)`, `input.typed()` | keys type, in the player's keyboard layout. Gives the text since the last call; `"\r"` is Enter, `"\b"` Backspace, `"\27"` Escape |
| `input.pressed(key)`, `input.down(key)` | `"t"`, `"5"`, `"enter"`, `"escape"`, `"tab"`, `"space"`, `"backspace"`, `"up"`, `"down"`, `"left"`, `"right"`, `"pageup"`, `"pagedown"`, `"home"`, `"end"`, `"slash"`, `"grave"` (backtick), `"f1"`..`"f12"` |
| `me()` | `{id, name}` |
| `players()`, `player(id)` | `{id, name, pos}` |
| `skin.set(hex)`, `skin.reset()`, `skin.current()` | play as another ped |
| `teleport.to(x, y, z)`, `teleport.busy()` | go to a place |
| `files.read(path)` | a file the resource sent (`files` in the manifest) |

Events: `tick` (every frame), `player_joined(p)`, `player_left(p)`,
`server_notice(text)`, `resource_started(name)`, `resource_stopping()`.

Client scripts can't run sixm's own commands (join, connect, name...), and
they get no keys while sixm's console (F8) is open. The console is sixm's
alone.

## The chat's events

`chat` is a resource like any other. Others can use its events:
- server → game `chat:add` `{kind, author, author_id, color, text, to, to_name}`,
  where kind is `say`, `near`, `me`, `whisper`, `server` or `system`;
- server → game `chat:suggestions` `{ {name, help}, ... }`;
- game → server `chat:message` `(text)`;
- within a game, `chat:add` from another resource's script: a line only that
  player sees.

For example, a resource on the server can greet a player with:
`net.emit(p.id, "chat:add", {kind = "system", text = "welcome!"})`.

## FiveM scripts

A folder with an `fxmanifest.lua` (or `__resource.lua`) is a resource too:
put the mod's folder here, under the name its author gave it, and `start` it.
sixm reads the manifest, runs the Lua as it is and shows its page. Nothing
connects to FiveM, and the mod stays under its own licence: credit its author.

What works:
- threads, `Wait`, timers, promises, events both ways, commands, key
  mappings (the keys of the manifest's author), `exports` within the resource;
- `vector2/3/4`, `json`, kept values (`SetResourceKvp`),
  `LoadResourceFile` and, on the server, `SaveResourceFile` for data files in
  the resource's own folder;
- pages with jQuery (`nui://game/ui/jquery.js`), `SendNUIMessage`, callbacks
  by `fetch`, `$.post` or `XMLHttpRequest`, and sound;
- game functions that **look**: entities, places, speeds, seats, models,
  vehicles and peds around, lines of sight.

What doesn't: functions that change the game (spawning, weapons, health,
clothes), the web (`PerformHttpRequest` always fails), databases, and other
resources' `exports` (ESX and QBCore). Starting one names in the log every
function it calls that sixm doesn't have. A car's plate reads as empty and
its class comes from a list of models: the game's own are not found yet.

Tried: the police radar [Wraith ARS 2X](https://github.com/WolfKnight98/wk_wars2x).

## Bug reports

The `bug` resource lets testers type `/bug <what happened>` in chat. The
server keeps each report in the resource's `store.json` (`r1`, `r2`, ...,
and `count`) with the player's place, the others who were in the server and
how far they were, and a `status` for you to change (`new`, `looking`,
`fixed in pNN`). One report each 20 seconds per player, 300 letters. `bugs`
in the server's console lists the latest ten.

## Browser-based interfaces (NUI)

See the SixM NUI guide (NUI.md at the repository root) for browser assets,
input focus, callbacks, and a complete example resource.
