# Updating a server

[Setup](../../apps/sixm-server/HOSTING.md) · [Settings](server-toml.md) · [Console](admin.md)

## Keep the world and the server identity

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

**Protocol must match.** This source uses protocol 11 and build 186.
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
