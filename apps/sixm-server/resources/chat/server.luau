--!strict
-- The chat's server side: every line goes through here, and this decides
-- who hears it. Players' games show what `chat:add` sends them.
--
-- From players:  net event `chat:message` (text), and the commands below.
-- To players:    `chat:add` {kind, author, author_id, color, text, to, to_name}
--                (kind: say, near, me, whisper, server, system),
--                `chat:suggestions` {{name, help}, ...} at join.

local MAX_LENGTH = 200 -- characters a line may have
local NEAR = 40 -- metres a /l line carries
local BURST, EVERY = 5, 1.5 -- lines at once, then one more every this many seconds

local COLOURS = {
	{ 120, 190, 255 },
	{ 255, 170, 90 },
	{ 140, 220, 140 },
	{ 240, 130, 200 },
	{ 250, 220, 110 },
	{ 150, 160, 255 },
	{ 110, 220, 210 },
	{ 230, 140, 120 },
}

local function colour(id: number)
	return COLOURS[(id % #COLOURS) + 1]
end

-- What a player may still send: {left, at}.
local allowance: { [number]: { left: number, at: number } } = {}
-- Whom each player last whispered with, for /r.
local last_whisper: { [number]: number } = {}

local function allowed(id: number): boolean
	if id == 0 then
		return true
	end
	local a = allowance[id] or { left = BURST, at = now() }
	a.left = math.min(BURST, a.left + (now() - a.at) / EVERY)
	a.at = now()
	allowance[id] = a
	if a.left < 1 then
		return false
	end
	a.left -= 1
	return true
end

-- A line as passed on: no control characters, spaces trimmed, at most
-- MAX_LENGTH characters (not bytes).
local function clean(text: any): string?
	if type(text) ~= "string" then
		return nil
	end
	text = text:gsub("%c", ""):match("^%s*(.-)%s*$")
	local ok, length = pcall(utf8.len, text)
	if not ok or length == nil then
		return nil -- not UTF-8
	end
	if length > MAX_LENGTH then
		text = text:sub(1, utf8.offset(text, MAX_LENGTH + 1) - 1)
	end
	if text == "" then
		return nil
	end
	return text
end

local function author(id: number)
	if id == 0 then
		return "server", { 250, 200, 90 }
	end
	local p = player(id)
	return p and p.name or ("#" .. id), colour(id)
end

local function line(kind: string, from: number, text: string, extra: { [string]: any }?)
	local name, c = author(from)
	local m = { kind = kind, author = name, author_id = from, color = c, text = text }
	for k, v in extra or {} do
		m[k] = v
	end
	return m
end

local function system(to: number, text: string)
	net.emit(to, "chat:add", { kind = "system", text = text })
end

-- Says a line from `from` to everyone (`kind` say or me).
local function to_all(kind: string, from: number, text: string?)
	local t = clean(text)
	if not t then
		return
	end
	if not allowed(from) then
		return system(from, "you are sending messages too fast: wait a moment")
	end
	print(kind == "me" and ("* " .. author(from) .. " " .. t) or (author(from) .. ": " .. t))
	net.emit(-1, "chat:add", line(kind, from, t))
end

net.on("chat:message", function(src: number, text: any)
	to_all("say", src, text)
end)

-- A player by "#id", id, name or the start of a name.
local function find(who: string): (number?, string?)
	local id = tonumber((who:gsub("^#", "")))
	if id and player(id) then
		return id
	end
	local low, exact, starts = who:lower(), {}, {}
	for _, p in players() do
		if p.name:lower() == low then
			table.insert(exact, p.id)
		elseif p.name:lower():sub(1, #low) == low then
			table.insert(starts, p.id)
		end
	end
	if #exact == 1 then
		return exact[1]
	elseif #exact == 0 and #starts == 1 then
		return starts[1]
	elseif #exact + #starts == 0 then
		return nil, "no player `" .. who .. "`"
	end
	return nil, "`" .. who .. "` could be several players: use #id"
end

local function whisper(src: number, to: number, text: string?)
	local t = clean(text)
	if not t then
		return
	end
	if to == src then
		return system(src, "whispering to yourself?")
	end
	if not allowed(src) then
		return system(src, "you are sending messages too fast: wait a moment")
	end
	local target = player(to)
	if not target then
		return system(src, "they are not here")
	end
	last_whisper[src], last_whisper[to] = to, src
	-- Whispers are not logged: they are between the two.
	local m = line("whisper", src, t, { to = to, to_name = target.name })
	net.emit(to, "chat:add", m)
	if src ~= 0 then
		net.emit(src, "chat:add", m)
	end
end

register_command("me", function(src, args, raw)
	to_all("me", src, raw:match("^%S+%s+(.*)$"))
end, { help = "an action: /me waves" })

local function near(src, args, raw)
	local t = clean(raw:match("^%S+%s+(.*)$"))
	if not t then
		return
	end
	if not allowed(src) then
		return system(src, "you are sending messages too fast: wait a moment")
	end
	local me = player(src)
	local heard = 0
	for _, p in players() do
		local close = p.id == src
		if not close and me and me.pos and p.pos and p.zone == me.zone then
			local dx, dy, dz = p.pos.x - me.pos.x, p.pos.y - me.pos.y, p.pos.z - me.pos.z
			close = math.sqrt(dx * dx + dy * dy + dz * dz) <= NEAR
		end
		if close then
			if p.id ~= src then
				heard += 1
			end
			net.emit(p.id, "chat:add", line("near", src, t))
		end
	end
	print(author(src) .. " (near, " .. heard .. " heard): " .. t)
end
register_command("l", near, { help = "to those within " .. NEAR .. " m: /l hello" })
register_command("near", near, { help = "as /l" })

local function whisper_command(src, args, raw)
	local who, text = raw:match("^%S+%s+(%S+)%s+(.*)$")
	if not who then
		return system(src, "/w <player> <text>")
	end
	local to, problem = find(who)
	if not to then
		return system(src, problem or "no such player")
	end
	whisper(src, to, text)
end
register_command("w", whisper_command, { help = "to one player: /w <name or #id> <text>" })
register_command("whisper", whisper_command, { help = "as /w" })
register_command("msg", whisper_command, { help = "as /w" })

register_command("r", function(src, args, raw)
	local to = last_whisper[src]
	if not to then
		return system(src, "no one has whispered with you yet")
	end
	whisper(src, to, raw:match("^%S+%s+(.*)$"))
end, { help = "answers the last whisper: /r <text>" })

register_command("say", function(src, args, raw)
	local t = clean(raw:match("^%S+%s+(.*)$"))
	if t then
		print("server: " .. t)
		net.emit(-1, "chat:add", line("server", 0, t))
	end
end, { help = "the server speaks: /say <text>", restricted = true })

register_command("players", function(src)
	local names = {}
	for _, p in players() do
		table.insert(names, "#" .. p.id .. " " .. p.name .. (p.zone ~= 0 and (" (zone " .. p.zone .. ")") or ""))
	end
	system(src, #names .. " in: " .. table.concat(names, ", "))
end, { help = "who is in" })

-- Story players and free roam are kept apart: a game says which it is when
-- it connects, story players go to STORY_ZONE and only they are in it.
local STORY_ZONE = 1
local story: { [number]: boolean } = {}

net.on("sixm:mode", function(src: number, on: any)
	local me = player(src)
	if not me then
		return
	end
	story[src] = on == true
	if story[src] and me.zone ~= STORY_ZONE then
		set_zone(src, STORY_ZONE)
		system(src, "story mode: you are with the other story players (zone " .. STORY_ZONE .. ")")
	elseif not story[src] and me.zone == STORY_ZONE then
		set_zone(src, 0)
		system(src, "you are back in free roam")
	end
end)

-- A story player watching a cutscene is alone, in a zone of their own.
local SCENE_ZONE = 1000

net.on("sixm:scene", function(src: number, on: any)
	local me = player(src)
	if not me or not story[src] then
		return
	end
	if on == true and me.zone == STORY_ZONE then
		set_zone(src, SCENE_ZONE + src)
	elseif on ~= true and me.zone == SCENE_ZONE + src then
		set_zone(src, STORY_ZONE)
	end
end)

register_command("zone", function(src, args)
	if src == 0 then
		return print("/zone is for players")
	end
	local me = player(src)
	if not me then
		return
	end
	if not args[1] then
		return system(src, "you are in zone " .. me.zone .. ": /zone <number> to change, /zone 0 for the main one")
	end
	local n = tonumber(args[1])
	if not n or n % 1 ~= 0 or n < 0 or n > 999 then
		return system(src, "zones are 0 to 999")
	end
	if story[src] and n ~= STORY_ZONE then
		return system(src, "story mode stays in zone " .. STORY_ZONE .. ": `story off` in F8 and restart for free roam")
	end
	if not story[src] and n == STORY_ZONE then
		return system(src, "zone " .. STORY_ZONE .. " is for story mode: `story on` in F8 and restart")
	end
	if not allowed(src) then
		return system(src, "wait a moment before changing zone again")
	end
	set_zone(src, n)
	system(src, "you are in zone " .. n)
end, { help = "a separate copy of the world: /zone <0-999>" })

-- The commands players may type, for the chat box's suggestions.
local function suggestions(): { { name: string, help: string } }
	local out = {}
	for _, c in commands() do
		if not c.restricted then
			table.insert(out, { name = c.name, help = c.help })
		end
	end
	return out
end

on("player_joined", function(p)
	net.emit(p.id, "chat:suggestions", suggestions())
	net.emit(-1, "chat:add", { kind = "system", text = p.name .. " joined" })
end)

on("player_left", function(p)
	allowance[p.id] = nil
	story[p.id] = nil
	last_whisper[p.id] = nil
	net.emit(-1, "chat:add", { kind = "system", text = p.name .. " left" })
end)

-- Started (or restarted) with players in: they get the suggestions again.
on("resource_started", function()
	net.emit(-1, "chat:suggestions", suggestions())
end)
