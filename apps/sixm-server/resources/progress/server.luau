-- XP, levels and three daily tasks.
--
-- Other resources say what a player did: call("progress", "did", id, what)
-- with a name from config.luau's `xp` (taxi, race_win, turf_take...). It's
-- safe to call when progress isn't running (call answers nil). Each did earns
-- that XP and counts towards today's tasks.
--
-- players: /level, /daily, /top
--
-- Kept by player key in the store, so it lasts across visits and restarts.
-- Days are UTC; the three tasks of a day are the same for everyone.

local C = PROGRESS
local ONLINE_EVERY = 600       -- seconds in the game for one `online`

local function say(id, text) net.emit(id, "chat:add", {kind="system", text=text}) end
local function shout(text) net.emit(-1, "chat:add", {kind="system", text=text}) end
local function key_of(id) local p = player(id) return p and p.key end

local function today() return os.time() // 86400 end

-- XP needed from level `l` to the next.
local function step_of(l) return C.level_base + C.level_step * (l - 1) end
-- Level and the XP into it, for a total.
local function level_of(xp)
	local l = 1
	while l < C.max_level and xp >= step_of(l) do xp -= step_of(l); l += 1 end
	return l, xp
end

-- The day's three tasks: picked from the list by the day number, so every
-- server and player agrees without keeping anything.
local function tasks_of(day)
	local n = #C.daily
	if n == 0 then return {} end
	local picked, used, seed, tries = {}, {}, day, 0
	while #picked < math.min(3, n) and tries < 1000 do
		tries += 1
		seed = (seed * 1103515245 + 12345) % 2147483648
		local i = seed // 65536 % n + 1
		if not used[i] then used[i] = true; table.insert(picked, C.daily[i]) end
	end
	return picked
end

local function load(k)
	local s = store.get("p:" .. k) or {}
	s.xp = s.xp or 0
	s.streak = s.streak or 0
	if s.day ~= today() then s.day, s.counts, s.done = today(), {}, {} end
	return s
end
local function save(k, s) store.set("p:" .. k, s) end

-- The top list: key -> {name, xp}, the best 50 kept.
local top = store.get("top") or {}
local function note_top(k, name, xp)
	top[k] = {name=name, xp=xp}
	local n, low, low_k = 0, math.huge, nil
	for key, t in top do
		n += 1
		if t.xp < low then low, low_k = t.xp, key end
	end
	if n > 50 and low_k then top[low_k] = nil end
	store.set("top", top)
end

local function pay(id, amount, why)
	if amount > 0 then pcall(call, "jobs", "pay", id, amount, why) end
end

-- The rank bar in the player's game (client.luau): level, XP into it, XP
-- for the next, what was just gained and why, and whether it was a rank up.
local function show(id, s, gained, why, up)
	local l, into = level_of(s.xp)
	net.emit(id, "progress:rank", {level=l, into=into, need=step_of(l), total=s.xp,
		gained=gained or 0, why=why, up=up or false, top=l >= C.max_level})
end

-- Adds XP, telling the player, and handles a level up.
local function give(id, k, s, xp, why)
	if xp <= 0 then return end
	local was = level_of(s.xp)
	s.xp += xp
	local now_l, into = level_of(s.xp)
	if why then say(id, string.format("+%d XP %s (level %d: %d/%d).", xp, why, now_l, into, step_of(now_l))) end
	show(id, s, xp, why, now_l > was)
	if now_l > was then
		local p = player(id)
		shout(string.format("%s reached level %d!", if p then p.name else "Someone", now_l))
		for l = was + 1, now_l do pay(id, C.level_cash * l, "for reaching level " .. l) end
	end
end

local function did(id, what, n)
	local k = key_of(id)
	local xp = C.xp[what]
	if not k or type(xp) ~= "number" then return false end
	n = if type(n) == "number" and n >= 1 then math.floor(n) else 1
	local s = load(k)
	give(id, k, s, xp * n, if what == "online" then nil else "for " .. string.gsub(what, "_", " "))
	-- Today's tasks.
	local tasks = tasks_of(s.day)
	for i, t in tasks do
		if t.what == what and not s.done[i] then
			s.counts[i] = (s.counts[i] or 0) + n
			if s.counts[i] >= t.count then
				s.done[i] = true
				say(id, string.format("Daily task done: %s.", string.format(t.text, t.count)))
				net.emit(id, "progress:task", {text=string.format(t.text, t.count)})
				give(id, k, s, C.daily_xp, "for a daily task")
				pay(id, C.daily_cash, "for a daily task")
				local all = true
				for j = 1, #tasks do if not s.done[j] then all = false end end
				if all then
					s.streak = if s.last_all == s.day - 1 then s.streak + 1 else 1
					s.last_all = s.day
					local bonus = C.streak_step * math.min(s.streak - 1, C.streak_max)
					say(id, string.format("All three daily tasks done! Streak: %d day%s.", s.streak, if s.streak == 1 then "" else "s"))
					give(id, k, s, C.all_xp + bonus, "for all three")
					pay(id, C.all_cash + bonus, "for all of today's tasks")
				end
			end
		end
	end
	save(k, s)
	local p = player(id)
	note_top(k, if p then p.name else "?", s.xp)
	return true
end

local function daily_card(id, s)
	local list = {}
	for i, t in tasks_of(s.day) do
		table.insert(list, {text=string.format(t.text, t.count), have=math.min(s.counts[i] or 0, t.count), count=t.count, done=s.done[i] == true})
	end
	net.emit(id, "progress:daily", {tasks=list, left=86400 - os.time() % 86400, cash=C.daily_cash, xp=C.daily_xp,
		streak=if s.last_all and s.last_all >= s.day - 1 then s.streak else 0})
end

-- A game's rank bar asks for the player's rank when it starts.
net.on("progress:hello", function(src)
	local k = key_of(src)
	if k then show(src, load(k)) end
end)

provide("did", function(id, what, n) return type(what) == "string" and did(id, what, n) end)
provide("level", function(id)
	local k = key_of(id)
	if not k then return nil end
	return (level_of(load(k).xp))
end)

-- Time in the game: one `online` for every 10 minutes.
local since = {}
on("player_left", function(p) since[p.id] = nil end)
local function tick()
	local t = now()
	for _, p in players() do
		since[p.id] = since[p.id] or t
		if t - since[p.id] >= ONLINE_EVERY then
			since[p.id] += ONLINE_EVERY
			did(p.id, "online")
		end
	end
	set_timeout(30000, tick)
end
set_timeout(30000, tick)

register_command("level", function(src)
	if src <= 0 then return print("Use /level in the game.") end
	local k = key_of(src)
	if not k then return end
	local s = load(k)
	local l, into = level_of(s.xp)
	local need = step_of(l)
	local bar = string.rep("#", math.floor(into / need * 20)) .. string.rep("-", 20 - math.floor(into / need * 20))
	say(src, if l >= C.max_level then string.format("Level %d (the top). %d XP in all.", l, s.xp)
		else string.format("Level %d [%s] %d/%d XP to level %d. %d XP in all.", l, bar, into, need, l + 1, s.xp))
end, {help="Your level and XP: /level", usage="/level", details={"shows your level and how far to the next: earn XP with jobs, races, sprints, turfs and bounties"}})

register_command("daily", function(src)
	if src <= 0 then
		for _, t in tasks_of(today()) do print(string.format(t.text, t.count)) end
		return
	end
	local k = key_of(src)
	if not k then return end
	local s = load(k)
	local left = 86400 - os.time() % 86400
	daily_card(src, s)
	say(src, string.format("Today's tasks (new ones in %dh %dm), $%d and %d XP each:", left // 3600, left % 3600 // 60, C.daily_cash, C.daily_xp))
	for i, t in tasks_of(s.day) do
		say(src, string.format("%s %s: %d/%d", if s.done[i] then "[done]" else "[ ]", string.format(t.text, t.count),
			math.min(s.counts[i] or 0, t.count), t.count))
	end
	if s.streak > 0 and s.last_all and s.last_all >= s.day - 1 then
		say(src, string.format("Streak: %d day%s. Do all three again to keep it.", s.streak, if s.streak == 1 then "" else "s"))
	end
end, {help="Today's three tasks: /daily", usage="/daily", details={"shows today's tasks and how far you are: each pays money and XP, all three a bonus that grows with your streak"}})

register_command("top", function(src)
	local list = {}
	for _, t in top do table.insert(list, t) end
	table.sort(list, function(a, b) return a.xp > b.xp end)
	local tell = function(text) if src > 0 then say(src, text) else print(text) end end
	if #list == 0 then return tell("Nobody has XP yet.") end
	tell("Top players:")
	for i = 1, math.min(10, #list) do
		tell(string.format("%d. %s: level %d (%d XP)", i, list[i].name, (level_of(list[i].xp)), list[i].xp))
	end
end, {help="The players with the most XP: /top", usage="/top", details={"lists the ten players with the most XP on this server"}})
