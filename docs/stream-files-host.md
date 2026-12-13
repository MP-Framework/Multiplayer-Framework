# Resource downloads (cache only)

In a native resource set `stream = true` in resource.toml. Place data under
stream/ next to the manifest; FiveM resources opt in automatically. Native
`stream_required = true` requires only that resource's files before
admission. Optional files download separately while playing. Older clients and bots still join without files.
Do not use this flag as proof a player has anything installed.

In server.toml, before any table:

    stream_player_kib = 512
    stream_server_kib = 4096

Rates are payload KiB/s, minimum 1. Set the total well below spare upload
capacity. At the server console use `downloads` for active key prefixes
and files. Changes apply on reconnect; restart the resource after changing
files. Keep the folder stable, private and free of links. No external mirrors.

The game posts a notification and console line. F9: `streams` shows bytes, speed and ETA or the offer. At 50 MB and above type
`streams download CODE` or `streams without CODE` using the displayed code.
No large transfer starts without approval; required and optional groups have
separate codes and prompts. A prompt expires after three minutes. Use `disconnect` to leave or `streams cancel` to stop. A required cancellation
ends the join. Approval covers only the selected required or optional group, the exact catalogue and this TLS certificate, in memory only. The 50 MB threshold is the total offer before splitting it into groups.
A direct unpinned connection does not authenticate a host name; prefer a
verified fingerprint. Shared hash cache: 20 GB including working space;
leave 256 MB free beyond the requested space. No content is mounted.
