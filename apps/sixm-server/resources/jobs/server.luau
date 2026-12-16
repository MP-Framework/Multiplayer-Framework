-- Jobs that pay, and the wallet they pay into.
--
-- /job taxi | delivery   a run between two of the server's job points: go to
--                        the first (pick up), then the second (drop off)
--                        before the time is up. Pay grows with the distance.
-- /job quit              ends the run, unpaid.
-- /money                 your wallet.
-- admins: /job point add <name> (where you stand) | remove <name> | list
--
-- The server checks each stop from where it sees the player, and a run done
-- faster than any car could is not paid. Wallets are kept by player key in
-- this resource's store; other resources can use them:
--   call("jobs", "balance", id), call("jobs", "pay", id, amount, why),
--   call("jobs", "charge", id, amount, why) -> true, or false when short.

local REACH = 15              -- m from a point that counts as there
local MIN_TRIP = 300          -- m between pick-up and drop-off, at least
local FASTEST = 70            -- m/s no car beats over a whole trip
local SLOWEST = 8             -- m/s the time allowed is figured from
local GRACE = 60              -- s extra on every run
local PER_KM = {taxi = 120, delivery = 90}
local BASE = {taxi = 40, delivery = 60}
local COOLDOWN = 20           -- s between runs
local MAX_POINTS = 60

local points = store.get("points") or {}
local spent = {}              -- id -> {since, total} spent in the game's shops this minute
local runs = {}               -- id -> {kind, from, to, stage, started, ends, pay}
local last_run = {}           -- id -> time the last run ended

local function say(id, text) net.emit(id, "chat:add", {kind="system", text=text}) end
local function key_of(id) local p = player(id) return p and p.key end
local function dist(a, b) local dx, dy = a.x - b.x, a.y - b.y return math.sqrt(dx * dx + dy * dy) end

local function balance(id)
	local k = key_of(id)
	return if k then (store.get("wallet:" .. k) or 0) else 0
end

local function add(id, amount, why)
	local k = key_of(id)
	if not k or type(amount) ~= "number" or amount ~= amount then return false end
	local now_has = (store.get("wallet:" .. k) or 0) + math.floor(amount)
	if now_has < 0 then return false end
	store.set("wallet:" .. k, now_has)
	net.emit(id, "jobs:money", now_has)
	if why then say(id, string.format("%s$%d %s. Wallet: $%d.", if amount >= 0 then "+" else "-", math.abs(math.floor(amount)), why, now_has)) end
	return true
end

provide("balance", function(id) return balance(id) end)
provide("pay", function(id, amount, why) return type(amount) == "number" and amount >= 0 and add(id, amount, why) end)
provide("charge", function(id, amount, why) return type(amount) == "number" and amount >= 0 and add(id, -amount, why) end)

local function mark(id)
	local r = runs[id]
	if not r then return net.emit(id, "jobs:mark", nil) end
	local at = if r.stage == 1 then r.from else r.to
	local what = if r.kind == "taxi" then (if r.stage == 1 then "Pick up" else "Drop off") else (if r.stage == 1 then "Collect" else "Deliver")
	net.emit(id, "jobs:mark", {x=at.x, y=at.y, z=at.z, label=what .. ": " .. at.name})
end

local function stop(id, text)
	runs[id] = nil
	last_run[id] = now()
	mark(id)
	if text then say(id, text) end
end

local function begin(id, kind)
	if runs[id] then return say(id, "You are on a run: /job quit to end it.") end
	if last_run[id] and now() - last_run[id] < COOLDOWN then
		return say(id, string.format("Next run in %d s.", math.ceil(COOLDOWN - (now() - last_run[id]))))
	end
	local p = player(id)
	if not p or not p.pos then return say(id, "Your position isn't known yet.") end
	if #points < 2 then return say(id, "This server has no job points yet: an admin adds them with /job point add <name>.") end
	-- The pick-up nearest the player among a few, so a run starts close by.
	local from, best
	for _, pt in points do
		local d = dist(pt, p.pos)
		if not best or d < best then from, best = pt, d end
	end
	local far = {}
	for _, pt in points do
		if pt ~= from and dist(pt, from) >= MIN_TRIP then table.insert(far, pt) end
	end
	if #far == 0 then return say(id, "No drop-off far enough from here. Try near another job point.") end
	local to = far[math.random(#far)]
	local trip = dist(from, to)
	local pay = BASE[kind] + math.floor(PER_KM[kind] * trip / 1000)
	runs[id] = {kind=kind, from=from, to=to, stage=1, pay=pay, trip=trip,
		ends=now() + best / SLOWEST + trip / SLOWEST + GRACE}
	mark(id)
	say(id, string.format("%s: %s at %s, then %s (%.1f km). Pays $%d. It's marked on your map.",
		if kind == "taxi" then "Taxi fare" else "Delivery", if kind == "taxi" then "pick up" else "collect",
		from.name, to.name, trip / 1000, pay))
end

local function step()
	local t = now()
	for id, r in runs do
		local p = player(id)
		if not p then
			runs[id] = nil
		elseif t > r.ends then
			stop(id, "Out of time: the run is off, unpaid.")
		elseif p.pos then
			local at = if r.stage == 1 then r.from else r.to
			if dist(p.pos, at) <= REACH then
				if r.stage == 1 then
					r.stage, r.picked = 2, t
					mark(id)
					say(id, string.format("%s. Now to %s.", if r.kind == "taxi" then "Passenger picked up" else "Package collected", r.to.name))
				elseif t - r.picked < r.trip / FASTEST then
					stop(id, "That was faster than any car: not paid.")
				else
					local pay = r.pay
					stop(id, nil)
					add(id, pay, if r.kind == "taxi" then "taxi fare" else "delivery")
					pcall(call, "progress", "did", id, r.kind)
				end
			end
		end
	end
	set_timeout(1000, step)
end
set_timeout(1000, step)

on("player_left", function(p) runs[p.id], last_run[p.id], spent[p.id] = nil, nil, nil end)
net.on("jobs:hello", function(src) mark(src); net.emit(src, "jobs:money", balance(src)) end)

-- What a player's game says they spent in one of its own shops (guns,
-- clothes, cars, property), once sixm shows the server wallet as the game's
-- money: a charge, in whole dollars, refused when short. A game can only
-- spend its own player's money, so the limits only guard against a client
-- bug draining a wallet; the game's own prices run to hundreds of thousands.
-- Edit them here. Every refusal is logged with the player and the amount.
-- The answer is always the balance (`jobs:money`), so the game can put its
-- own number back after a refusal.
local SPEND_MAX_ONCE = 5000000
local SPEND_MAX_MINUTE = 5000000
net.on("jobs:spent", function(src, amount, what)
	local ok, why = false, "not a whole amount"
	if type(amount) == "number" and amount == amount and amount >= 1 and amount <= SPEND_MAX_ONCE
		and amount == math.floor(amount) then
		local t, w = now(), spent[src]
		if not w or t - w.since >= 60 then w = {since=t, total=0}; spent[src] = w end
		if w.total + amount <= SPEND_MAX_MINUTE then
			local label = if type(what) == "string" then string.sub(what, 1, 40) else "the game"
			ok = add(src, -amount, "spent in " .. label)
			if ok then w.total += amount else why = "short" end
		else
			why = "over the minute's limit"
		end
	elseif type(amount) == "number" and amount > SPEND_MAX_ONCE then
		why = "over the limit for one purchase"
	end
	if not ok then
		print(string.format("spent refused: #%d %s amount=%s balance=%d", src, why, tostring(amount), balance(src)))
		net.emit(src, "jobs:money", balance(src))
	end
end)

register_command("money", function(src)
	if src <= 0 then return print("Use /money in the game.") end
	say(src, string.format("Wallet: $%d.", balance(src)))
end, {help="Your wallet: /money", usage="/money", details={"shows what your wallet holds: earn with /job taxi or /job delivery"}})

register_command("job", function(src, args)
	local tell = function(text) if src > 0 then say(src, text) else print(text) end end
	local verb = args[1] and string.lower(args[1])
	if verb == "taxi" or verb == "delivery" then
		if src <= 0 then return tell("Jobs are for players in the game.") end
		return begin(src, verb)
	end
	if verb == "quit" then
		if runs[src] then return stop(src, "Run ended, unpaid.") end
		return tell("You are not on a run.")
	end
	if verb == "point" then
		if src > 0 and not is_admin(src) then return tell("Admin access required.") end
		local what = args[2] and string.lower(args[2])
		local name = args[3] and table.concat(args, " ", 3)
		if what == "add" then
			if src <= 0 then return tell("Add a point from the game: it goes where you stand.") end
			if not name or #name > 32 then return tell("Usage: /job point add <name, up to 32 characters>") end
			local p = player(src)
			if not p or not p.pos then return tell("Your position isn't known yet.") end
			for i, pt in points do if pt.name == name then table.remove(points, i) break end end
			if #points >= MAX_POINTS then return tell(string.format("At most %d job points.", MAX_POINTS)) end
			table.insert(points, {name=name, x=p.pos.x, y=p.pos.y, z=p.pos.z})
			store.set("points", points)
			return tell(string.format("Job point %s saved where you stand (%d in all). Put them on roads.", name, #points))
		end
		if what == "remove" then
			for i, pt in points do
				if pt.name == name then
					table.remove(points, i)
					store.set("points", points)
					return tell("Removed the job point " .. name .. ".")
				end
			end
			return tell("No job point called " .. tostring(name) .. ".")
		end
		if #points == 0 then return tell("No job points.") end
		for _, pt in points do tell(string.format("%s: %.0f, %.0f", pt.name, pt.x, pt.y)) end
		return
	end
	tell("Usage: /job taxi | delivery | quit; admins: /job point add <name> | remove <name> | list")
end, {help="Jobs that pay: /job taxi, /job delivery, /job quit", usage="/job <taxi | delivery | quit>",
	details={"taxi, delivery: a run between two job points, paid by distance", "quit: ends your run, unpaid",
		"admins: point add <name> (where you stand, on a road), point remove <name>, point list"},
	complete={{"taxi", "delivery", "quit", "point"}}})
