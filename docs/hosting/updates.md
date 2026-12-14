# Updating a server

[Setup](../../apps/sixm-server/HOSTING.md) · [Settings](server-toml.md) · [Console](admin.md)

## Restart from the console

Type `restart` in the server window (`restart now` skips the 30-second
countdown, `restart cancel` calls it off: [the command](admin.md#restart-and-update)).
The server tells its players, stops as Ctrl+C stops it, and starts again
with the same settings, key, certificate, port and data. If the
[latest release](https://github.com/traidy2222/sixm/releases/latest) is a
newer build, it starts on that.

An update is taken only if all of these hold, and otherwise the server
restarts on the build it has and prints why:

- `update.json` is signed with the release key, the same check the game's own
  updates use, and its build is higher than the running one.
- The release has a server program for this system: `sixm-server.exe` (Windows),
  `sixm-server-linux-x86_64` or `sixm-server-linux-aarch64`. Releases so far
  ship only the Windows one.
- The signed manifest gives the program's SHA-256, and the download matches
  it. A release that signs only the game's DLL has no server update: the
  release's `SHA256SUMS.txt` carries no signature, so it is not enough.
- It runs on this machine (`--help`) before anything is replaced.

**Plain process (Windows or Linux).** The download is checked as
`sixm-server.new1.exe` (`sixm-server.new1` on Linux; the number counts the
restarts asked for) beside the running program. After the clean stop the running program becomes
`sixm-server.previous.exe` and the new one takes its name. On Linux the
server starts again in the same process: the same terminal, and a service
manager such as systemd sees no stop. On Windows it starts again in the same
window, as a new process. The `start.bat` in release zips from this version
on sets `SIXM_RESTART=exit` and starts the server again itself when it ends
with code 75. An older `start.bat` shows its "Press any key" line after a
restart while the server keeps running. Take `start.bat` from a new zip, or
start `sixm-server.exe` directly. Under another service manager, set
`SIXM_RESTART=exit` and have it restart the server on exit code 75. The program's folder must be writable by the
server; if it is not, it restarts on the old build. If the new build then
can't start (a setting it doesn't accept, say), the previous program is put
back and started, and the new one is kept as `sixm-server.failed.exe`. The
same happens at the next start if the new build ended before it had started
(a crash), so `start.bat` or a service manager doesn't start it over and
over; until it has started, `sixm-server.unproven` beside it names the
previous program. If the last save fails while stopping, the server doesn't
restart: it says so and stays stopped. To go back by hand, stop the server and rename `sixm-server.previous.exe` to
`sixm-server.exe`.

**Docker.** The image's own program can't be replaced, so a newer build is
downloaded into the data volume, `server-update/` (`SIXM_UPDATE_DIR`), with
its original signed manifest in `server-update/build`. The server exits with code 75 and
the container's restart policy starts it again: `compose.yml` has
`restart: unless-stopped`; with `docker run`, give `--restart unless-stopped`
or the container stays stopped. On every start the entrypoint runs the
downloaded build only if it is newer than the image's build, still has the
signed hash, runs, and hasn't failed to start (or ended before it started)
before. Otherwise it runs the image's build. Building
a newer image wins over an older download. Delete `server-update/` to always
use the image's build. A restart ends `docker attach`: attach again.

**What stays as it was.** Everything listed below under "Keep". Your
resources aren't updated. In Docker, the entrypoint's `init` adds any new
default resource folders; it doesn't change existing ones. Compare and copy
changed bundled resources as in step 4 below.

Only a program the SixM release key signed is started, and that is checked
again right before. It can't guard against somebody changing the file at that
very moment, so **whoever may write into the update folder can run programs as
your server**. That is the folder of `sixm-server`, or the one in
`SIXM_UPDATE_DIR` (in Docker `server-update/` in the data volume), also when
you mount it from somewhere else. Give write access only to yourself and the
account the server runs as, not to a backup, cache or file-share account. If
you can't, set `SIXM_SERVER_UPDATE=off` and, in Docker, keep that folder empty
and read-only.

To restart without looking for an update, start the server with the
environment variable `SIXM_SERVER_UPDATE=off`.

## Update by hand

### Keep the world and the server identity

1. Check `players`, arrange downtime, then press Ctrl+C in the server window.
   Wait for exit. If you see “what resources stored last could not be written”,
   check storage before proceeding. Shutdown waits up to two seconds for the store flush.
2. Make a private backup of the whole working folder, including the old executable.
   Include any settings, identity and resource paths outside that folder too.
   Keep the same launch arguments. Use the checklist below if moving machines.
3. In a **separate empty folder**, use the new server executable and run
   `sixm-server init` to get that version's template and bundled resources.
   Compare them with your backup. Running init over the old folder alone is
   **not an upgrade**: it writes missing files but keeps existing ones.
4. Replace the executable. Copy new or changed bundled scripts, manifests and
   UI files from the staged `resources/` into your configured resource folder.
   Merge local edits rather than replacing customised folders. Keep saved data.
   Compare new template settings with your file, keeping your choices.
5. Start from the usual working folder. Check the printed port, certificate
   fingerprint against your previous one, build policy and `resources` status.
   Confirm `who`, `world` and `admin list`. If something is wrong, stop and
   restore the matched backup before letting players back in.

| Keep | Why |
| --- | --- |
| `server.toml` or the file selected by `--config`, plus adjacent `admins.txt` | Startup settings and persistent grants. |
| `sixm-server.key` and `sixm-server.cert` | Listing identity and certificate. For a custom key path the certificate uses that path with trailing `.key` stripped and `.cert` appended. Do not publish either file. |
| `sixm-server.story.key` and `sixm-server.character-names.json` if present | Second listing identity and unique-name registry. Custom key paths replace the last extension with `story.key` and `character-names.json` respectively. |
| Entire configured resource tree | Preserve custom resources and saved files including each resource's `store.json` and, where used, `kvp.json`. |

For the [container](../../apps/sixm-server/docker/Dockerfile), keep the data volume
when replacing the image. Its [entrypoint](../../apps/sixm-server/docker/entrypoint.sh)
runs init on startup, so the same resource comparison still matters.

## Which clients can join?

**Protocol must match.** This source uses protocol 11 and build 188.
If the client's protocol is lower, update the client. If higher, update
the server. Neither setting below fixes a protocol mismatch.

For matching protocols, leave `min_build` out to follow each new server's
build automatically. A number above the server build is capped at that build.
A lower number stays pinned across updates. Startup prints the effective
`builds: min_build=… old_builds=…` line.

- `old_builds = "warn"` (default): an older or unreported build can still
  join if other checks pass. The player receives a private update notice.
- `old_builds = "refuse"`: reject those clients before admission. A build equal
  to or higher than the effective minimum passes this check.
- `min_build = 0`: no build warning or refusal, even in refuse mode.

For a gradual rollout, start with warnings. Once players have updated,
change to refusal and restart. To give a fixed grace period for the previous
build, for example, set these above `[list]` and remove the pin afterwards:

```toml
min_build = 184
old_builds = "refuse"
```

[Initial files](../../apps/sixm-server/src/config.rs) · [Build](../../crates/larp-net/src/lib.rs) · [Protocol](../../crates/larp-net/src/proto.rs) · [Join checks](../../crates/larp-net/src/server.rs)
