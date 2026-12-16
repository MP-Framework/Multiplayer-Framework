-- Something to do on a server that is otherwise free roam: every few
-- minutes an event, announced in chat and marked on everyone's map.
--
--   race    a track from the race resource: go to its start and open it.
--   meet    a car meet at a spot an admin saved.
--   bounty  the player with the most kills lately is marked on the map;
--           whoever takes them down is named. Only when enough are on.
--           Tells other resources: bounty:claimed(killer, kills) and
--           bounty:survived(target, kills); this one pays nothing.
--
-- Off until an admin turns it on (/event on): it comes with every server.
--
-- /event                       what is on, and when the next one comes
-- admins: /event on|off, /event now [race|meet|bounty], /event every <minutes>,
--         /event spot add <name> | remove <name> | list

local LEAD = 300              -- s between the announcement and a race or meet
local MEET_FOR = 900          -- s a meet stays marked
local BOUNTY_FOR = 300        -- s a bounty runs
local BOUNTY_KILLS = 3        -- kills in KILL_WINDOW that make a bounty
local KILL_WINDOW = 900       -- s
local BOUNTY_PLAYERS = 3      -- players on, at least
local MAX_SPOTS = 20

local every = store.get("every") or 20      -- minutes between events
local enabled = store.get("enabled") == true -- events by themselves
local spots = store.get("spots") or {}
local turn = 0                               -- which kind comes next
local current = nil                          -- {kind, name, x, y, z, ends, target?}
local next_at = now() + 120                  -- the first a little after a start
local kills = {}                             -- id -> list of times

local function say(id, text) net.emit(id, "chat:add", {kind="system", text=text}) end
local function shout(text) net.emit(-1, "chat:add", {kind="system", text=text}) end
local function name_of(id) return ((player(id) or {}).name) or ("#" .. id) end

local function show(target)
	if current then
		net.emit(target, "events:mark", {x=current.x, y=current.y, z=current.z, label=current.label})
	else
		net.emit(target, "events:mark", nil)
	end
end

local function finish(text)
	if text then shout(text) end
	current = nil
	show(-1)
end

local function tracks()
	local list = call("race", "tracks")
	return if type(list) == "table" then list else {}
end

local function recent_kills(id)
	local t, n = now(), 0
	for _, at in kills[id] or {} do
		if t - at <= KILL_WINDOW then n += 1 end
	end
	return n
end

local function top_killer()
	local best, most = nil, BOUNTY_KILLS - 1
	for _, p in players() do
		local n = recent_kills(p.id)
		if n > most and p.pos then best, most = p.id, n end
	end
	return best, most
end

local starters = {}

function starters.race()
	local list = tracks()
	if #list == 0 then return false end
	local t = list[math.random(#list)]
	current = {kind="race", name=t.name, x=t.x, y=t.y, z=t.z, ends=now() + LEAD, label="Race: " .. t.name}
	shout(string.format("Race event: %s in %d minutes. Its start is marked on your map: drive there and open it, then /race join.", t.name, LEAD // 60))
	return true
end

function starters.meet()
	if #spots == 0 then return false end
	local s = spots[math.random(#spots)]
	current = {kind="meet", name=s.name, x=s.x, y=s.y, z=s.z, ends=now() + LEAD + MEET_FOR, label="Car meet: " .. s.name}
	shout(string.format("Car meet at %s in %d minutes: bring your best car. It's marked on your map.", s.name, LEAD // 60))
	return true
end

function starters.bounty()
	if #players() < BOUNTY_PLAYERS then return false end
	local id, n = top_killer()
	if not id then return false end
	local p = player(id)
	current = {kind="bounty", name=p.name, target=id, kills=n, x=p.pos.x, y=p.pos.y, z=p.pos.z, ends=now() + BOUNTY_FOR,
		label="Bounty: " .. p.name}
	shout(string.format("Bounty on %s (%d kills lately)! They're marked on your map for %d minutes. Take them down.", p.name, n, BOUNTY_FOR // 60))
	say(id, "You have a bounty on you: everyone can see you on the map. Survive " .. (BOUNTY_FOR // 60) .. " minutes.")
	return true
end

local ORDER = {"race", "bounty", "meet"}

local function start(kind)
	if kind then return starters[kind]() end
	for i = 1, #ORDER do
		local k = ORDER[(turn + i - 1) % #ORDER + 1]
		if starters[k]() then
			turn = (turn + i) % #ORDER
			return true
		end
	end
	return false
end

on("player_died", function(p, death)
	local killer = death and death.killer
	if killer and killer ~= p.id and player(killer) then
		kills[killer] = kills[killer] or {}
		table.insert(kills[killer], now())
		if #kills[killer] > 20 then table.remove(kills[killer], 1) end
	end
	if current and current.kind == "bounty" and current.target == p.id then
		if killer and killer ~= p.id and player(killer) then
			-- The victim's game reports the killer. This is a claim, not proof.
			local kills = current.kills or 0
			finish(string.format("%s took down %s and claimed the bounty!", name_of(killer), current.name))
			emit("bounty:claimed", killer, kills)
		else
			finish(string.format("%s went down: the bounty is off.", current.name))
		end
		kills[p.id] = nil
	end
end)

on("player_left", function(p)
	if current and current.kind == "bounty" and current.target == p.id then
		finish(string.format("%s left: the bounty is off.", current.name))
	end
	kills[p.id] = nil
end)

on("player_joined", function(p) show(p.id) end)
net.on("events:hello", function(src) show(src) end)

local function step()
	local t = now()
	if current then
		if current.kind == "bounty" then
			local p = player(current.target)
			if p and p.pos then
				current.x, current.y, current.z = p.pos.x, p.pos.y, p.pos.z
				show(-1)
			end
		end
		if t >= current.ends then
			if current.kind == "bounty" then
				local target, n = current.target, current.kills or 0
				finish(string.format("%s survived the bounty!", current.name))
				-- Only someone still here, and alive: a death ends it before this.
				if player(target) then emit("bounty:survived", target, n) end
			else
				finish(nil)
			end
			next_at = t + every * 60
		end
	elseif t >= next_at then
		if enabled and start() then show(-1) end
		next_at = t + every * 60
	end
	set_timeout(5000, step)
end
set_timeout(5000, step)

local function admin(src) return src <= 0 or is_admin(src) end

register_command("event", function(src, args)
	local tell = function(text) if src > 0 then say(src, text) else print(text) end end
	local verb = args[1] and string.lower(args[1])
	if verb == nil then
		if current then tell(current.label .. ": it's marked on your map.") else tell("No event right now.") end
		if not enabled then return tell("Events don't start by themselves on this server.") end
		return tell(string.format("Next event in about %d minutes.", math.max(0, math.ceil((next_at - now()) / 60))))
	end
	if not admin(src) then return tell("Admin access required.") end
	if verb == "on" or verb == "off" then
		enabled = verb == "on"
		store.set("enabled", enabled)
		next_at = now() + 120
		return tell(if enabled then string.format("Events are on: one every %d minutes, the first in 2.", every) else "Events are off: only /event now starts one.")
	end
	if verb == "now" then
		if current then return tell("An event is on: " .. current.label .. ".") end
		local kind = args[2] and string.lower(args[2])
		if kind and not starters[kind] then return tell("Kinds: race, meet, bounty.") end
		if start(kind) then show(-1) else tell("Nothing to start: no tracks, no meet spots, or no bounty target.") end
		next_at = now() + every * 60
		return
	end
	if verb == "every" then
		local m = tonumber(args[2])
		if not m or m < 5 or m > 240 then return tell("Usage: /event every <minutes, 5-240>") end
		every = math.floor(m)
		store.set("every", every)
		next_at = math.min(next_at, now() + every * 60)
		return tell(string.format("An event every %d minutes.", every))
	end
	if verb == "spot" then
		local what = args[2] and string.lower(args[2])
		local name = args[3] and table.concat(args, " ", 3)
		if what == "list" or what == nil then
			if #spots == 0 then return tell("No meet spots.") end
			for _, s in spots do tell(string.format("%s: %.0f, %.0f", s.name, s.x, s.y)) end
			return
		end
		if what == "add" then
			if src <= 0 then return tell("Add a spot from the game: it goes where you stand.") end
			if not name or #name > 32 then return tell("Usage: /event spot add <name, up to 32 characters>") end
			local p = player(src)
			if not p or not p.pos then return tell("Your position isn't known yet.") end
			for i, s in spots do if s.name == name then table.remove(spots, i) break end end
			if #spots >= MAX_SPOTS then return tell(string.format("At most %d meet spots.", MAX_SPOTS)) end
			table.insert(spots, {name=name, x=p.pos.x, y=p.pos.y, z=p.pos.z})
			store.set("spots", spots)
			return tell("Meet spot " .. name .. " saved where you stand.")
		end
		if what == "remove" then
			for i, s in spots do
				if s.name == name then
					table.remove(spots, i)
					store.set("spots", spots)
					return tell("Removed the meet spot " .. name .. ".")
				end
			end
			return tell("No meet spot called " .. tostring(name) .. ".")
		end
	end
	tell("Usage: /event | admins: /event on|off, /event now [race|meet|bounty], /event every <minutes>, /event spot add|remove|list")
end, {help="Events: races, car meets and bounties every few minutes: /event", usage="/event [now|every|spot]",
	details={"no value: what is on and when the next comes", "admins: on|off (off by default)", "admins: now [race|meet|bounty] starts one",
		"admins: every <minutes> (5-240)", "admins: spot add <name> (where you stand), spot remove <name>, spot list"},
	complete={{"on", "off", "now", "every", "spot"}}})
