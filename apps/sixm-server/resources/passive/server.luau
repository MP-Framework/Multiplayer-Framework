-- Passive mode, safe zones and a server-wide PvP switch.
--
-- Hits between players reach their target through the server (the `impact`
-- event), so the server drops the ones these rules forbid. Nothing here
-- touches the game's own people or traffic: only player against player
-- (and against the car a player sits in).
--
-- /passive [on|off]  anyone: you can't hurt players and they can't hurt you.
--                    Turning it on waits ON_DELAY seconds and is refused for
--                    FIGHT_COOLDOWN seconds after you last hit a player.
-- /safezone add <metres> <name> | remove <name> | list   admins: zones where
--                    no player can hurt another, marked on everyone's map.
-- /pvp [on|off]      admins: off makes the whole server peaceful.

local ON_DELAY = 10          -- s from /passive on until it holds
local FIGHT_COOLDOWN = 60    -- s after your last hit on a player
local CHECK_EVERY = 1000     -- ms between zone checks
local MAX_ZONES = 20         -- the map's marks are shared by all resources
local SAID_EVERY = 5         -- s between "they're protected" notices per attacker

local passive = {}           -- id -> true once it holds
local pending = {}           -- id -> time it holds
local last_hit = {}          -- id -> time they last hit a player
local inside = {}            -- id -> zone name they stand in
local said = {}              -- attacker id -> time last told
local zones = store.get("zones") or {}
local pvp = store.get("pvp") ~= false

local function say(id, text)
	net.emit(id, "chat:add", {kind="system", text=text})
end

local function zone_at(pos)
	if not pos then return nil end
	for _, z in zones do
		local dx, dy = pos.x - z.x, pos.y - z.y
		if dx * dx + dy * dy <= z.r * z.r then return z.name end
	end
	return nil
end

local function send_zones(target)
	local marks = {}
	for _, z in zones do
		table.insert(marks, {x=z.x, y=z.y, z=z.z, name=z.name})
	end
	net.emit(target, "passive:zones", marks)
end

local function save_zones()
	store.set("zones", zones)
	send_zones(-1)
end

-- Why player `id` can't be hurt by or hurt others now, or nil.
local function protected(id)
	if not pvp then return "PvP is off on this server" end
	if passive[id] then return "in passive mode" end
	if inside[id] then return "in the safe zone " .. inside[id] end
	return nil
end

-- The players in shared car `obj`.
local function aboard(obj)
	local list = {}
	for _, p in players() do
		if p.car and p.car.object == obj then table.insert(list, p.id) end
	end
	return list
end

local function refuse(from, why)
	local t = now()
	if from > 0 and (not said[from] or t - said[from] >= SAID_EVERY) then
		said[from] = t
		notice(from, "Your hit didn't count: " .. why .. ".")
	end
	return false
end

on("impact", function(from, hit)
	local target = hit.target or {}
	local victims = {}
	if target.player then
		victims = {target.player}
	elseif target.object then
		victims = aboard(target.object)
	end
	if #victims == 0 or from <= 0 then return end
	local hits_player = false
	for _, v in victims do
		if v ~= from then hits_player = true end
	end
	if not hits_player then return end
	local own = protected(from)
	if own then
		return refuse(from, "you are " .. (if passive[from] then "in passive mode" elseif inside[from] then "in a safe zone" else "on a server with PvP off"))
	end
	for _, v in victims do
		local why = v ~= from and protected(v)
		if why then
			local name = (player(v) or {}).name or ("#" .. v)
			return refuse(from, name .. " is " .. why)
		end
	end
	last_hit[from] = now()
end)

register_command("passive", function(src, args)
	if src <= 0 then return print("Use /passive in the game.") end
	local word = args[1] and string.lower(args[1])
	local want
	if word == nil then
		want = not (passive[src] or pending[src])
	elseif word == "on" or word == "off" then
		want = word == "on"
	else
		return say(src, "Usage: /passive [on|off]")
	end
	if not want then
		local was = passive[src] or pending[src]
		passive[src], pending[src] = nil, nil
		net.emit(src, "passive:state", false)
		return say(src, if was then "Passive mode is off: you can fight and be hurt." else "Passive mode is already off.")
	end
	if passive[src] then return say(src, "Passive mode is already on.") end
	local since = last_hit[src] and now() - last_hit[src]
	if since and since < FIGHT_COOLDOWN then
		return say(src, string.format("You hit a player %d s ago: passive mode can go on in %d s.", math.floor(since), math.ceil(FIGHT_COOLDOWN - since)))
	end
	pending[src] = now() + ON_DELAY
	say(src, string.format("Passive mode goes on in %d s.", ON_DELAY))
end, {help="Passive mode: you can't hurt players and they can't hurt you: /passive [on|off]", usage="/passive [on|off]",
	details={"no value: switches it on or off", string.format("on: holds after %d s, not within %d s of hitting a player", ON_DELAY, FIGHT_COOLDOWN), "off: at once"},
	complete={{"on", "off"}}})

register_command("safezone", function(src, args)
	if src > 0 and not is_admin(src) then return say(src, "Admin access required.") end
	local tell = function(text) if src > 0 then say(src, text) else print(text) end end
	local what = args[1] and string.lower(args[1])
	if what == "list" or what == nil then
		if #zones == 0 then return tell("No safe zones.") end
		for _, z in zones do tell(string.format("%s: %d m around %.0f, %.0f", z.name, z.r, z.x, z.y)) end
		return
	end
	if what == "add" then
		local r = tonumber(args[2])
		local name = args[3] and table.concat(args, " ", 3)
		if not r or r < 10 or r > 500 or not name or #name > 32 then
			return tell("Usage: /safezone add <metres 10-500> <name, up to 32 characters>")
		end
		if src <= 0 then return tell("Add a zone from the game: it goes where you stand.") end
		local p = player(src)
		if not p or not p.pos then return tell("Your position isn't known yet.") end
		for i, z in zones do if z.name == name then table.remove(zones, i) break end end
		if #zones >= MAX_ZONES then return tell(string.format("At most %d safe zones.", MAX_ZONES)) end
		table.insert(zones, {name=name, x=p.pos.x, y=p.pos.y, z=p.pos.z, r=math.floor(r)})
		save_zones()
		return tell(string.format("Safe zone %s: %d m around you.", name, math.floor(r)))
	end
	if what == "remove" then
		local name = args[2] and table.concat(args, " ", 2)
		for i, z in zones do
			if z.name == name then
				table.remove(zones, i)
				save_zones()
				return tell("Removed the safe zone " .. name .. ".")
			end
		end
		return tell("No safe zone called " .. tostring(name) .. ".")
	end
	tell("Usage: /safezone add <metres> <name> | remove <name> | list")
end, {restricted=true, help="Safe zones where players can't hurt each other: /safezone add|remove|list",
	usage="/safezone add <metres> <name> | remove <name> | list",
	details={"add: a zone around where you stand, 10-500 m", "remove: by its name", "list: every zone"},
	complete={{"add", "remove", "list"}}})

register_command("pvp", function(src, args)
	if src > 0 and not is_admin(src) then return say(src, "Admin access required.") end
	local word = args[1] and string.lower(args[1])
	if word == "on" or word == "off" then
		pvp = word == "on"
		store.set("pvp", pvp)
		net.emit(-1, "chat:add", {kind="system", text=if pvp then "PvP is on: players can hurt each other." else "PvP is off: players can't hurt each other."})
	end
	local text = "PvP is " .. (if pvp then "on" else "off") .. "."
	if src > 0 then say(src, text) else print(text) end
end, {restricted=true, help="Whether players can hurt each other on this server: /pvp [on|off]", usage="/pvp [on|off]",
	complete={{"on", "off"}}})

-- Passive mode holding after its wait, and who stands in which zone.
local function check()
	local t = now()
	for id, at in pending do
		if t >= at then
			pending[id] = nil
			if player(id) then
				passive[id] = true
				net.emit(id, "passive:state", true)
				say(id, "Passive mode is on: you can't hurt players and they can't hurt you.")
			end
		end
	end
	for _, p in players() do
		local z = zone_at(p.pos)
		if z ~= inside[p.id] then
			if z then
				notice(p.id, "Safe zone " .. z .. ": no fighting here.")
			elseif inside[p.id] then
				notice(p.id, "You left the safe zone " .. inside[p.id] .. ".")
			end
			inside[p.id] = z
		end
	end
	set_timeout(CHECK_EVERY, check)
end
set_timeout(CHECK_EVERY, check)

on("player_joined", function(p) send_zones(p.id) end)
on("player_left", function(p)
	passive[p.id], pending[p.id], last_hit[p.id], inside[p.id], said[p.id] = nil, nil, nil, nil, nil
end)
-- A client script that (re)started asks for the zones.
net.on("passive:hello", function(src) send_zones(src); net.emit(src, "passive:state", passive[src] == true) end)
