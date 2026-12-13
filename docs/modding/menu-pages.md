# F3 resource page (187)

Client Luau, one page per resource. In t187, emit stays in one client VM; net.emit goes to the server. The new ui.page bridge never broadcasts either. Use on, not net.on:

```lua
local function publish(enabled)
    if type(ui.page) ~= "function" then return end
    ui.page({title="Trips", rows={
        {id="toggle", label="Join trips", state=enabled},
        {id="list", label="Open trips", number=3},
        {id="end", label="End trip", admin=true},
    }})
end
on("menu_select", function(id)
    if id == "toggle" then net.emit("trips:toggle") end
    -- Handle other known IDs here, never execute the ID.
end)
on("resource_started", function() publish(false) end)
net.on("trips:state", function(enabled) publish(enabled == true) end)
```

Call ui.page(table) to replace the entire snapshot whenever data changes, ui.page(nil) to withdraw. Stop removes it automatically. Returns true on success, false for invalid data. Keep commands usable without F3 or on older clients. Title and label: nonblank UTF-8 without controls, at most 48 and 80 bytes respectively. Rows: dense list of 1–100; unique case-sensitive ASCII id (1–48 letters, digits, underscore or hyphen). Optional state and admin are booleans; optional number is an integer from -1000000 to 1000000. State and number are display only. No owner, command string, target or argument field. Use a stable ID per action, never recycle an ID for a different target.

Activation closes F3 and queues menu_select(id) only to the current owning client VM. An outdated selection can be discarded; do not rely on delivery. Only admins see admin rows, based on the peds server reply at opening. Visibility is not permission. Recheck sender, role, feature switch, target, rate and current game state on the server for every request; publish confirmed state, not optimistic changes.

Up to 64 publishing resources. Each snapshot must fit the NUI data limits.

The title is a row of the main menu, after Vehicles and Characters. Number and state stand at the end of a row, state as On or Off.

F3 snapshots descriptions, state and numbers when opened. Reopen for current data. Stop or withdrawal removes the listing even while open. Changing a title, row order, label, ID or admin flag invalidates earlier selections; updating only state or number leaves them valid. Server actions must check current state even if displayed values are older.
