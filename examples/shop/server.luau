-- Free samples only. No wallet, payment or permanent item.
local samples = {road="Clear road ahead!", sky="Blue skies!"}

register_command("demoshop", function(id, args)
    if id == 0 then return end
    local p = player(id)
    if not p or p.zone ~= 0 then return end
    local sample = samples[args[1]]
    notice(id, sample or "Free postcards: /demoshop road or /demoshop sky")
end)
