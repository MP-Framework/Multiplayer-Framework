-- This resource can open the settings and read the local mute list, but cannot
-- read the mic or override preferences. Recorder and push-to-talk are native.
local last_mutes = nil

local function sync_mutes()
    if type(voice) ~= "table" or type(voice.mutes) ~= "function" or type(emit_server) ~= "function" then return end
    local ids = voice.mutes()
    if type(ids) ~= "table" then return end
    local parts = {}
    for _, id in ids do
        table.insert(parts, tostring(id))
    end
    local key = table.concat(parts, ",")
    if key ~= last_mutes then
        last_mutes = key
        emit_server("voice:mutes", ids)
    end
end

on("resource_started", function()
    if voice ~= nil and voice.wideband ~= nil then voice.wideband() end
    sync_mutes()
    set_interval(1000, sync_mutes)
end)

register_command("voice", function()
    if voice ~= nil and voice.settings ~= nil then voice.settings() end
end, {help = "open MP Framework voice settings; your talk key is N unless you change it", usage = "/voice",
    details = {"no values: opens the voice settings; /voicerange sets how far you carry"}})
