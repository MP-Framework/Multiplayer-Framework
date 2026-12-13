-- One public announcement, addressed to the requesting connection only.
local deadline = now() + 15
local delivered = {}
net.on("bulletin:ready", function(id)
    local left = math.floor((deadline - now()) * 1000)
    if left > 0 and not delivered[id] then
        delivered[id] = true
        net.emit(id, "bulletin:show", "Gate opens soon", "Depot", "warning", left)
    end
end)
on("player_left", function(p) delivered[p.id] = nil end)
