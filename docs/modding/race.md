# A first checkpoint race

[Enable the optional resource](../hosting/admin.md) and drive in zone zero in free roam.
An admin runs `/race create`, presses F7 on the starting line, drives at least
40 m, then presses F7 again at each turn and the finish. Use `/race mark` instead
if that key conflicts. Save before anybody joins: `/race save lap`. This replaces
the same name. Names are 1–20 lowercase letters, numbers, underscores or hyphens.
Keep up to 20 tracks of 2–32 points. To reuse one: `/race load lap`.

Meet at the start. Each driver (including the host if racing) types `/race join`
within 15 m. The admin types `/race start`. Stay there until Go. The right HUD
counts down and shows the next gate number, distance and compass offsets, not
a map pin. Drive within 12 m of each gate in order. Slow down at the gates:
the server checks samples, not the line between them. Use `/race results` after
the last driver finishes. Times use the server clock, not a client's stopwatch.
Use `/race leave` to quit or, as admin, `/race cancel` to close the whole race.

## Read the scripts

1. In [server.luau](../../apps/sixm-server/resources/race/server.luau), follow
   `action`. Both slash commands and F3 choices reach it. The server supplies
   the sender and checks rights, rate, world and driving state. No action takes
   another driver's ID, time or checkpoint coordinates.
2. Each racer remembers the current driving run and the next gate. Every
   100 ms, `step` checks only that gate. A reported death, exit, loss of fresh
   updates or world change drops that entry. Disconnect removes it too.
3. [client.luau](../../apps/sixm-server/resources/race/client.luau) displays
   directions only. Old clients without menu pages can still use commands.

One lobby, 12 drivers, 30 minutes to prepare, 15 minutes to finish. Reloading
clears sessions and times, not saved tracks. Positions originate on clients:
this is for friendly races, not prizes or proof of fair driving.
