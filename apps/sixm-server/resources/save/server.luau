--!strict
-- A player is known by their key. Free roam only (zone 0): story mode keeps
-- its own save. Nothing is saved for a player until their game has put them
-- back, so a join can't overwrite the place with where the game starts.

local EVERY = 5000

local ready: { [number]: boolean } = {}
local peds: { [number]: string? } = {}

local function save(id: number)
	local p = player(id)
	if not ready[id] or not p or not p.pos or p.zone ~= 0 then
		return
	end
	store.set(p.key, { x = p.pos.x, y = p.pos.y, z = p.pos.z, ped = peds[id] })
end

net.on("save:hello", function(src: number)
	local p = player(src)
	if p and p.zone == 0 then
		net.emit(src, "save:restore", store.get(p.key) or false)
	end
end)

-- Sent only once the game is back where it was: saving starts with the first.
net.on("save:ped", function(src: number, ped: any)
	ready[src] = true
	peds[src] = if type(ped) == "string" and #ped <= 16 and string.match(ped, "^%x+$") then ped else nil
end)

set_interval(EVERY, function()
	for _, p in players() do
		save(p.id)
	end
end)

on("player_left", function(p: any)
	ready[p.id] = nil
	peds[p.id] = nil
end)
