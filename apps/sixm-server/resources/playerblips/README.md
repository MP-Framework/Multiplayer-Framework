# Player blips

A client-only server resource for radar and map markers. Enable it on the server by placing this folder under `resources/playerblips`. It uses the SixM client's bounded `playerblips.enable(boolean)` capability. No separate server script, native access from Lua, or additional network messages are needed.

Markers default to on when supported. Use `/blips` to toggle them, `/blips on` or `/blips off` to set them explicitly, and `/blips status` to check. This changes only your own display for the current resource session. Older clients can join but won't see markers.
