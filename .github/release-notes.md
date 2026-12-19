# MP Framework 196

The update people share: built from four days of what you told us on Discord and in the issue tracker. Install trouble, PS5, desync you could see, crashes on busy servers, and what RP owners asked for, plus own models with their own pictures and a much bigger FiveM layer. About 130 pull requests from 13 people. **Servers should move to 196 too:** a server with `same_build` (the default) lets in only its own build, and games on an older build update themselves. **This update has a new `sixm_host.dll`**: the launcher brings it; if you copy files by hand, take both DLLs from the ZIP.

## 🛠️ Install and launcher
- **The launcher finds any runner by its folder.** It shows "installed" where MP Framework really loads, and offers to move files that sit in the wrong mods folder (the top cause of "Not Installed" with the files there).
- **No more "file in use" updates.** An update of `sixm.dll` or the host while the game runs is held and finished at the next start.
- **VODKA starts through its own launcher**, so your VODKA settings apply.
- **The release page says which file to download**, with readable file labels.

## 🎮 PS5
- **One ELF.** Send `sixm-bridge-ps5.elf` and nothing else: the bridge carries the game side and puts it into the game itself. No Leonida to send any more.
- **KiwiRP, XEL and FiveM resources on PS5**, outfits, server sounds, a permission list for server effects (`caps.txt`), pad menus for mod pages, and crash fixes.
- **Install guide in English, Spanish and Portuguese.**
- **Servers can tell PS5 players apart:** their name ends in ` [PS5]` and the server log marks the client.

## 🚗 Cars and players
- **Free roam starts on the street again.** Since 19 December everyone loaded into a stuck tower flat or elevator with no traffic: the game turns away a save older than 21 days, and MP Framework's built-in save had just passed that. While free roam loads it, the game now sees the save's own date, and its real clock is back the moment the world is up. Story saves and your PC's clock are untouched. Found and fixed by TideOPL.
- **The enter button at a car another player drives seats you as a passenger** instead of pulling the driver out (#663). Helicopters still play the pilot jack (#675).
- **Crash on busy servers fixed** (#732): a ghost car is only taken away when nothing holds on to it, and we ask the game in a way that doesn't fault.
- **Other players wear their real loadout:** carried weapons are shared.
- **Clothes:** copies take off what their owner took off, looks over 32 colours keep their preset, and NPC copies are the same person as the owner's.
- **You hear players get in and out of shared cars.**
- **Poses hold steady through moves.**
- **Photo Mode opens again** in free roam.
- **Hide nudity (experimental):** nude characters are dressed on your screen only.

## 🚓 Police and the world
- **`cops = false` calms an officer already fighting near you at once**, and prison guards stay at their posts.
- **Empty world, money:** a server can block stock ATMs, rentals and trunk loot (#640), and `hide_cash` hides the cash counter on any server (#646).

## 🏙️ Own models and maps
- **Own models draw their own pictures:** textures and UVs, with faces checked for the right winding.
- **Every named model gets its own key**, no donor props and no 39-model limit, and **packs hold up to 4096 models**, made across frames so loading doesn't freeze the game.
- **Bigger resources:** 16 MiB per resource, parts up to 65,000 triangles.
- **No more stutter with big packs:** model boxes are fitted once per load, a little each frame, instead of every model twice a second. A 3000-model pack drove 40 minutes at speed with smooth frames and flat memory, where 195 dropped to 17 fps with 400 ms hitches.
- **Collision:** built-in props placed solid get collision.
- **Map objects** are matched by their real height, a create is never repeated, and a restarted map pack shows its own models again.
- **Tools:** OBJ files to named models, baking a map's props into a few models, and the first map converter that reads **your own install** (nothing from any game is shipped).

## 🗺️ The map
- **500 marks on the map**, each resource up to its own share (100, `server.toml` can raise it) (#676).
- **Marks in the pause map's list**, and resources can register **PNG map icons**.
- **`map.numbers`** puts numbers on the game's map (postals), and scripts can **set your waypoint**, so the game draws the GPS route.

## 🖥️ For hosts and scripters
- **Who joins:** resources decide with `player_connecting`, and FiveM's `playerConnecting` with deferrals.
- **Web requests and WebSockets from server scripts**, only to the hosts the owner allows (#716).
- **GlobalState**, a player's time online, heading and velocity, and server events for shared objects coming and going.
- **`skin.make` and `peds.place`:** looks made to measure.
- **Resources:** cross-resource `@file.lua` imports, `LoadResourceFile`, resource listing and ordered autostart.
- **Faster scripts:** a tick looks only at the timers that are due, and the time limit reads the clock less often.
- **Saves:** rejected `store.set` edits stay out of later saves; daily SQLite backups are checked before they are counted or deleted.
- **Server:** a refused start exits with code 1; the Docker image says its commit in `--version`.
- **Server list** syncs every 150 s, so it lasts the busiest night.

## 📜 FiveM layer
- **Dozens of new functions:** peds (dead, ragdoll, armed, on foot, in vehicles, cause and source of death), vehicles (engine, repair, doors, lights, siren, body health), players (control, invincible, tokens), blips and routes, screen effects and filters, clocks and time, controls, shape tests, `IsPointInAngledArea`, entity matrices and offsets, quaternions, msgpack, `promise.all`, and KVP saves with retry and flush.
- **Events:** `weaponDamageEvent` (cancellable), `chatMessage`, `entityCreated`/`entityRemoved`, deaths and respawns, baseevents.
- **Systems:** routing buckets, state bags, spawnmanager and its exports, DrawMarker, animations, screen fades, the wanted level and the loading screen.
- **The porting guide** says what works now, by area.

## 🐧 Linux and fixes
- **Native Linux build for PengVIn (experimental):** `mp-framework-pengvin-linux-x64.tar.gz` holds `libsixm.so` for the PengVIn runner, built on MP Framework's new platform layer. Not tried in a game yet: Linux players, please tell us how it goes. Proton with VODKA keeps working as before.
- **Linux menus:** the mouse clicks where it points at 1440p and 4K.
- **Host:** survives a bad pointer the game sometimes leaves in its target scan (a crash in long drives).
- **Weapon gives** return the right result type.

## ⚠️ What we couldn't check
- **The PengVIn Linux build** hasn't been run in a game.
- **The launcher changes** weren't tried in a live game: tell us if adding a runner, moving files or updating while playing goes wrong.
- **Empty-world ATMs, rentals and cash** were checked in the logs, not by eye.
