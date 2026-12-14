--!strict
-- No client event invokes these actions.
local next_at: { [number]: number } = {}

local function message(args: { string }): string?
	local text = table.concat(args, " ")
	local length = utf8.len(text)
	if not length or length == 0 or length > 160 then
		return nil
	end
	for _, cp in utf8.codes(text) do
		if cp < 32 or (cp >= 127 and cp <= 159)
			or (cp >= 0x2028 and cp <= 0x202E) or (cp >= 0x2066 and cp <= 0x2069) then
			return nil
		end
	end
	return text
end

local function reject(src: number, why: string)
	print("announce #" .. src .. ": " .. why)
	if src ~= 0 then
		notice(src, why)
	end
end

register_command("announce", function(src, args)
	if not is_admin(src) then
		return reject(src, "only an admin may announce")
	end
	local at = now()
	if at < (next_at[src] or 0) then
		return reject(src, "Please wait a moment before announcing again.")
	end
	local text = message(args)
	if not text then
		return reject(src, "usage: /announce <message, 1-160 characters>")
	end
	next_at[src] = at + 5
	print("announce #" .. src .. ": broadcast")
	net.emit(-1, "chat:add", { kind = "server", text = "An admin: " .. text })
end, { restricted = true, help = "public notice: /announce <message>", usage = "/announce <message>",
	details = { "message: 1 to 160 characters, shown to everyone as from an admin; one every 5 seconds" } })

on("player_left", function(p)
	next_at[p.id] = nil
end)

local ready = {}
local function run(src, action, id, reason, ticket)
	if not is_admin(src) then return end
	if src ~= 0 and now() < (ready[src] or 0) then
		return notice(src, "Please wait a moment before trying again.")
	end
	if src ~= 0 then ready[src] = now() + 1 end
	local result = moderate(src, action, id, reason, ticket)
	if src == 0 then print(result) elseif result ~= "" then notice(src, result) end
end

on("player_left", function(p) ready[p.id] = nil end)

local function target(src, args, action)
	if not is_admin(src) then return end
	local id = tonumber(string.match(args[1] or "", "^#(%d+)$") or "")
	local reason = if #args < 2 then "Removed by an admin" else message({table.unpack(args, 2)})
	if not id or id < 1 or id > 4294967295 or not reason then
		local usage = "Use " .. action .. " #id [reason up to 160 characters]."
		if src == 0 then print(usage) else notice(src, usage) end
		return
	end
	run(src, action, id, reason)
end

register_command("kick", function(src, args)
	if src ~= 0 and args[1] == "list" then return run(src, "list", 0, "") end
	if src ~= 0 and args[1] == "confirm" and #args == 3 then
		local id = tonumber(string.match(args[2], "^#(%d+)$") or "")
		if id and id >= 1 and id <= 4294967295 then
			return run(src, "confirm", id, "Removed by an admin", args[3])
		end
	end
	target(src, args, "kick")
end, {restricted=true, help="Remove a player: /kick #id [reason]", usage="/kick #id [reason]",
	details={"#id: the player's number, from /players", "reason: up to 160 characters, shown to them", "/kick list: who was kicked lately"}, complete={{"list"}}})

register_command("ban", function(src, args)
	target(src, args, "ban")
end, {restricted=true, help="Ban a player: /ban #id [reason]", usage="/ban #id [reason]",
	details={"#id: the player's number, from /players", "reason: up to 160 characters, shown to them", "/bans lists bans, /unban <number> lifts one"}})

local function number(src, args, action)
	local n = tonumber(string.match(args[1] or "", "^%d+$") or "")
	if #args == 0 and action == "bans" then n = 0 end
	if #args > 1 or not n or n > 4294967295 or (n == 0 and action == "unban") then
		local usage = "Use bans to find the number, then unban <number>."
		if src == 0 then print(usage) else notice(src, usage) end
		return
	end
	run(src, action, n, "")
end

register_command("whitelist", function(src, args)
	run(src, "whitelist", 0, table.concat(args, " "))
end, {restricted=true, help="Manage invitations: /whitelist [on|off|add|remove|refused]",
	usage="/whitelist [on | off | add <who> [name] | remove <number> | refused | <after number>]",
	details={"nothing: the invitations; a number shows those after it", "on: only invited players may join (everyone in now is invited)",
		"off: anyone may join", "add: invite #id, a key, or r<number> from refused, with a name", "remove: take back invitation <number>",
		"refused: who was turned away lately"}, complete={{"on", "off", "add", "remove", "refused"}}})

register_command("bans", function(src, args) number(src, args, "bans") end,
	{restricted=true, help="Show bans: /bans [after number]", usage="/bans [number]", details={"number: show the bans after it"}})
register_command("unban", function(src, args) number(src, args, "unban") end,
	{restricted=true, help="Remove a ban: /unban <number>", usage="/unban <number>", details={"number: the ban's number, from /bans"}})

local function movement(src, args, action)
	local accept = action == "acceptbring"
	if src == 0 then return print("Use this command in Free Roam.") end
	if not accept and not is_admin(src) then return end
	if now() < (ready[src] or 0) then return notice(src, "Please wait a moment before trying again.") end
	ready[src] = now() + 1
	local id = tonumber(string.match(args[1] or "", "^#(%d+)$") or "")
	if not id or id < 1 or id > 4294967295 or #args ~= (if accept then 2 else 1)
		or (accept and not string.match(args[2], "^%d+$")) then
		return notice(src, "Use /" .. action .. " #id" .. (if accept then " code" else ""))
	end
	local reply = moderate(src, action, id, args[2] or "")
	if reply ~= "" then notice(src, reply) end
end

-- Admins moving players at once (/tp <who> <to>, which the waypoint
-- resource's /tp turns into /move): "admin", or "off" for nobody.
local moves = "admin"

-- The players `word` names, for `src`: a name start, #id, or a selector
-- (@s you, @p the nearest, which can be you, @r anyone else, @a everyone
-- else). Nil and why when it names nobody.
local function pick(src: number, word: string): ({ any }?, string?)
	local here = {}
	for _, p in players() do
		if p.zone == 0 then table.insert(here, p) end
	end
	local me = player(src)
	local s = string.lower(word)
	if s == "@s" then
		return if me then { me } else nil, "You aren't in the game."
	elseif s == "@a" then
		-- Admins aren't moved by other admins.
		local all = {}
		for _, p in here do
			if p.id ~= src and not is_admin(p.id) then table.insert(all, p) end
		end
		return if #all > 0 then all else nil, "Nobody else is here."
	elseif s == "@r" then
		local all = {}
		for _, p in here do
			if p.id ~= src then table.insert(all, p) end
		end
		return if #all > 0 then { all[math.random(#all)] } else nil, "Nobody else is here."
	elseif s == "@p" then
		local at = me and me.pos
		if not at then return nil, "Your position isn't known yet." end
		local best, gap = nil, math.huge
		for _, p in here do
			if p.pos then
				local d = (p.pos.x-at.x)^2 + (p.pos.y-at.y)^2 + (p.pos.z-at.z)^2
				if d < gap then best, gap = p, d end
			end
		end
		return if best then { best } else nil, "Nobody is near."
	elseif string.sub(s, 1, 1) == "@" then
		return nil, "Use @s (you), @p (the nearest), @r (anyone) or @a (everyone)."
	end
	local id = tonumber(string.match(word, "^#(%d+)$") or "")
	if id then
		local p = player(id)
		return if p and p.zone == 0 then { p } else nil, "Nobody here has the number #" .. id .. "."
	end
	local found = {}
	for _, p in here do
		local name = string.lower(p.name)
		if name == s then return { p } end
		if string.sub(name, 1, #s) == s then table.insert(found, p) end
	end
	if #found == 1 then return found end
	if #found == 0 then return nil, "Nobody here is called " .. word .. "." end
	return nil, "More than one player's name starts with " .. word .. ". Use their #id."
end

register_command("move", function(src, args)
	if src == 0 then return print("Use this command in Free Roam.") end
	if moves ~= "admin" then return notice(src, "This server has turned off moving other players.") end
	if not is_admin(src) then return notice(src, "Only an admin can move other players.") end
	if now() < (ready[src] or 0) then return notice(src, "Please wait a moment before trying again.") end
	ready[src] = now() + 1
	if #args ~= 2 then
		return notice(src, "Use /tp <who> <to>, e.g. /tp An @s. For a name with a space in it, use their #id.")
	end
	local who, why = pick(src, args[1])
	if not who then return notice(src, why or "Nobody to move.") end
	local to, where = pick(src, args[2])
	if not to then return notice(src, where or "Nowhere to go.") end
	if #to ~= 1 then return notice(src, "Name one player to go to.") end
	local dest = to[1]
	local moved, left, last = 0, 0, ""
	for _, p in who do
		if p.id ~= dest.id then
			local reply = moderate(src, "tp", p.id, tostring(dest.id))
			if reply == "Moved." then moved += 1 else left += 1; last = reply end
		end
	end
	if moved + left == 0 then return notice(src, "They are already there.") end
	local text = "Moved " .. moved .. (if moved == 1 then " player" else " players") .. " to " .. dest.name .. "."
	if left > 0 then
		text ..= " " .. left .. " couldn't be: " .. last .. " (admins aren't moved, and both must be alive in main Free Roam)"
	end
	notice(src, text)
end, {restricted=true, help="as /tp <who> <to>: move players at once",
	usage="/move <who> <to>",
	details={"who: a name start, #id, @s (you), @p (the nearest), @r (anyone) or @a (everyone)",
		"to: one player, the same way, e.g. /tp @a @s brings everyone to you"}})

register_command("goto", function(s,a) movement(s,a,"goto") end, {restricted=true, help="Visit a player: /goto #id",
	usage="/goto #id", details={"#id: the player to go to, from /players; they are told"}})
register_command("bring", function(s,a) movement(s,a,"bring") end, {restricted=true, help="Invite a player: /bring #id",
	usage="/bring #id", details={"#id: the player to invite over; they choose to come (/tp <who> @s moves them at once)"}})
register_command("acceptbring", function(s,a) movement(s,a,"acceptbring") end, {help="Accept an invitation: /acceptbring #id code",
	usage="/acceptbring #id <code>", details={"#id and code: as the admin's invitation says"}})
