-- Crews and turf.
--
-- A crew is a named group of players, kept by player key. Crew-mates can't
-- hurt each other, talk on /c, and see each other on the map.
-- Turf is an area an admin marks; a crew takes it by holding it: one of its
-- members inside, nobody from another crew inside, for HOLD seconds. Each
-- turf pays its crew's members who are on now and then (through the jobs
-- resource's wallet).
--
-- /crew                         your crew
-- /crew create <name>           a new crew, led by you
-- /crew invite <player id>      leader: asks them in
-- /crew join <name>             takes up an invite
-- /crew leave, /crew kick <id>  (leader: kick; a leader leaving ends the crew)
-- /c <text>                     to your crew
-- /turf                         who holds what
-- admins: /turf add <metres> <name> | remove <name>

local HOLD = 60               -- s to take a turf
local PAY_EVERY = 600         -- s
local PAY = 50                -- per turf, to each member on
local MAX_MEMBERS = 12
local MAX_TURFS = 12
local NAME_MAX = 20

local crews = store.get("crews") or {}       -- name -> {leader=key, members={key=name}}
local turfs = store.get("turfs") or {}       -- list of {name, x, y, z, r, owner}
local invites = {}                           -- id -> crew name
local taking = {}                            -- turf name -> {crew, since}
local paid_at = now()

local function say(id, text) net.emit(id, "chat:add", {kind="system", text=text}) end
local function key_of(id) local p = player(id) return p and p.key end
local function save() store.set("crews", crews) end
local function save_turfs() store.set("turfs", turfs) end

local function crew_of(id)
	local k = key_of(id)
	if not k then return nil end
	for name, c in crews do
		if c.members[k] then return name, c end
	end
	return nil
end

local function online(name)
	local list = {}
	local c = crews[name]
	if not c then return list end
	for _, p in players() do
		if p.key and c.members[p.key] then table.insert(list, p) end
	end
	return list
end

local function tell_crew(name, text)
	for _, p in online(name) do say(p.id, "[" .. name .. "] " .. text) end
end

-- Crew-mates' places and the turfs, for each player's map.
local function marks_for(id)
	local list = {}
	for _, t in turfs do
		table.insert(list, {x=t.x, y=t.y, z=t.z, label=string.sub("Turf " .. t.name .. ": " .. (t.owner or "nobody"), 1, 32)})
	end
	local name = crew_of(id)
	if name then
		for _, p in online(name) do
			if p.id ~= id and p.pos and #list < 18 then
				table.insert(list, {x=p.pos.x, y=p.pos.y, z=p.pos.z, label=string.sub(p.name, 1, 32)})
			end
		end
	end
	return list
end

on("impact", function(from, hit)
	local victim = hit.target and hit.target.player
	if not victim or victim == from or from <= 0 then return end
	local a, b = crew_of(from), crew_of(victim)
	if a and a == b then return false end
end)

local function inside(t, p)
	if not p.pos then return false end
	local dx, dy = p.pos.x - t.x, p.pos.y - t.y
	return dx * dx + dy * dy <= t.r * t.r
end

local function step()
	local t0 = now()
	for _, t in turfs do
		local here = {}
		for _, p in players() do
			if inside(t, p) then
				local c = crew_of(p.id)
				if c then here[c] = true end
			end
		end
		local only, count = nil, 0
		for c in here do only, count = c, count + 1 end
		local k = taking[t.name]
		if count == 1 and only ~= t.owner then
			if not k or k.crew ~= only then
				taking[t.name] = {crew=only, since=t0}
				tell_crew(only, string.format("Taking %s: hold it for %d s.", t.name, HOLD))
				if t.owner then tell_crew(t.owner, only .. " is taking your turf " .. t.name .. "!") end
			elseif t0 - k.since >= HOLD then
				local was = t.owner
				t.owner = only
				taking[t.name] = nil
				save_turfs()
				net.emit(-1, "chat:add", {kind="system", text=string.format("%s took the turf %s%s.", only, t.name, if was then " from " .. was else "")})
				for _, p in players() do
					if inside(t, p) and crew_of(p.id) == only then pcall(call, "progress", "did", p.id, "turf_take") end
				end
			end
		elseif k then
			taking[t.name] = nil
			if count == 0 or only == t.owner then tell_crew(k.crew, "You lost your hold on " .. t.name .. ".") end
		end
	end
	if t0 - paid_at >= PAY_EVERY then
		paid_at = t0
		for _, t in turfs do
			if t.owner then
				for _, p in online(t.owner) do pcall(call, "jobs", "pay", p.id, PAY, "from the turf " .. t.name) end
			end
		end
	end
	for _, p in players() do net.emit(p.id, "crews:marks", marks_for(p.id)) end
	set_timeout(3000, step)
end
set_timeout(3000, step)

register_command("crew", function(src, args)
	if src <= 0 then return print("/crew is for players.") end
	local verb = args[1] and string.lower(args[1])
	local mine, c = crew_of(src)
	local k = key_of(src)
	if verb == nil then
		if not mine then return say(src, "You're in no crew: /crew create <name>, or /crew join <name> when asked.") end
		local names = {}
		for _, n in c.members do table.insert(names, n) end
		return say(src, string.format("%s (%d): %s", mine, #names, table.concat(names, ", ")))
	end
	if verb == "create" then
		local name = args[2] and table.concat(args, " ", 2)
		if mine then return say(src, "Leave " .. mine .. " first.") end
		if not name or #name < 2 or #name > NAME_MAX or not string.match(name, "^[%w %-_]+$") then
			return say(src, "Usage: /crew create <name: 2-" .. NAME_MAX .. " letters, digits, spaces>")
		end
		for other in crews do
			if string.lower(other) == string.lower(name) then return say(src, "There is a crew called that.") end
		end
		crews[name] = {leader=k, members={[k]=player(src).name}}
		save()
		return say(src, "You lead the crew " .. name .. ": /crew invite <player id> to ask people in.")
	end
	if verb == "invite" then
		if not mine or c.leader ~= k then return say(src, "Only a crew's leader invites.") end
		local id = tonumber(args[2])
		local p = id and player(id)
		if not p then return say(src, "Usage: /crew invite <player id> (the number by their name).") end
		local n = 0 for _ in c.members do n += 1 end
		if n >= MAX_MEMBERS then return say(src, "Your crew is full.") end
		invites[id] = mine
		say(id, string.format("%s asks you into the crew %s: /crew join %s", player(src).name, mine, mine))
		return say(src, "Asked " .. p.name .. ".")
	end
	if verb == "join" then
		local name = args[2] and table.concat(args, " ", 2)
		if mine then return say(src, "Leave " .. mine .. " first.") end
		if not name or invites[src] ~= name or not crews[name] then return say(src, "You have no invite to " .. tostring(name) .. ".") end
		invites[src] = nil
		crews[name].members[k] = player(src).name
		save()
		return tell_crew(name, player(src).name .. " joined the crew.")
	end
	if verb == "leave" then
		if not mine then return say(src, "You're in no crew.") end
		if c.leader == k then
			tell_crew(mine, "The crew " .. mine .. " is no more: its leader left.")
			crews[mine] = nil
			for _, t in turfs do if t.owner == mine then t.owner = nil end end
			save_turfs()
		else
			c.members[k] = nil
			tell_crew(mine, player(src).name .. " left the crew.")
			say(src, "You left " .. mine .. ".")
		end
		return save()
	end
	if verb == "kick" then
		if not mine or c.leader ~= k then return say(src, "Only a crew's leader kicks.") end
		local id = tonumber(args[2])
		local pk = id and key_of(id)
		if not pk or not c.members[pk] or pk == k then return say(src, "Usage: /crew kick <player id> of someone in your crew.") end
		c.members[pk] = nil
		save()
		say(id, "You were taken out of the crew " .. mine .. ".")
		return tell_crew(mine, player(id).name .. " is out of the crew.")
	end
	say(src, "Usage: /crew [create <name> | invite <id> | join <name> | leave | kick <id>]")
end, {help="Crews: /crew create, invite, join, leave, kick", usage="/crew [create <name> | invite <id> | join <name> | leave | kick <id>]",
	details={"no value: your crew", "create <name>: a crew you lead", "invite <id>, kick <id>: leader only", "join <name>: when invited", "leave: a leader leaving ends the crew"},
	complete={{"create", "invite", "join", "leave", "kick"}}})

register_command("c", function(src, args)
	if src <= 0 then return end
	local mine = crew_of(src)
	if not mine then return say(src, "You're in no crew.") end
	local text = string.sub(table.concat(args, " "), 1, 200)
	if #text == 0 then return end
	tell_crew(mine, player(src).name .. ": " .. text)
end, {help="Talk to your crew: /c <text>", usage="/c <text>", details={"text: goes to your crew-mates who are on"}})

register_command("turf", function(src, args)
	local tell = function(text) if src > 0 then say(src, text) else print(text) end end
	local verb = args[1] and string.lower(args[1])
	if verb == nil then
		if #turfs == 0 then return tell("No turf on this server.") end
		for _, t in turfs do tell(string.format("%s: %s", t.name, t.owner or "nobody's")) end
		return
	end
	if src > 0 and not is_admin(src) then return tell("Admin access required.") end
	if verb == "add" then
		local r, name = tonumber(args[2]), args[3] and table.concat(args, " ", 3)
		if src <= 0 then return tell("Add turf from the game: it goes where you stand.") end
		if not r or r < 30 or r > 400 or not name or #name > 24 then return tell("Usage: /turf add <metres 30-400> <name>") end
		local p = player(src)
		if not p or not p.pos then return tell("Your position isn't known yet.") end
		if #turfs >= MAX_TURFS then return tell("At most " .. MAX_TURFS .. " turfs.") end
		table.insert(turfs, {name=name, x=p.pos.x, y=p.pos.y, z=p.pos.z, r=math.floor(r)})
		save_turfs()
		return tell("Turf " .. name .. " marked around you.")
	end
	if verb == "remove" then
		local name = args[2] and table.concat(args, " ", 2)
		for i, t in turfs do
			if t.name == name then table.remove(turfs, i) save_turfs() return tell("Removed the turf " .. name .. ".") end
		end
		return tell("No turf called " .. tostring(name) .. ".")
	end
	tell("Usage: /turf | admins: /turf add <metres> <name>, /turf remove <name>")
end, {help="Turf: who holds what: /turf", usage="/turf [add <metres> <name> | remove <name>]",
	details={"no value: every turf and its crew", "admins: add <metres> <name> (around you), remove <name>"}})

on("player_left", function(p) invites[p.id] = nil end)
