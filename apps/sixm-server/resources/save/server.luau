--!strict
-- Keep each player's free-roam position and look, keyed by their identity.
-- Free roam only (zone 0): story mode keeps its
-- own save, and the game itself keeps nothing of free roam (it starts from
-- the same save every time). Nothing is saved for a player until their game
-- has put them back, so a join can't overwrite the record with where the game
-- starts.
--
-- Kept in the server's database (data/db/save.db, or PostgreSQL), or in
-- store.json when the database is turned off. A record from before the
-- database (store.json) is moved over the first time its player comes back.
local EVERY = 5000

local function null(v: any): any
	return if v == nil then db.NULL else v
end

local function value(v: any): any
	return if v == db.NULL then nil else v
end

local function hex(v: any, most: number): string?
	return if type(v) == "string" and #v >= 1 and #v <= most and v:match("^%x+$") then v:lower() else nil
end

-- The database, or store.json: nil until the tables are made.
local use_db: boolean? = nil
local recs: { [number]: any } = {}
local ready: { [number]: boolean } = {}
db.transaction({
	"CREATE TABLE IF NOT EXISTS players(owner TEXT PRIMARY KEY, x DOUBLE PRECISION, y DOUBLE PRECISION, z DOUBLE PRECISION, ped TEXT, preset TEXT, outfit TEXT)",
}, function(ok: any, err: any)
	use_db = ok == true
	if not use_db then
		print("records are kept in store.json: " .. tostring(err))
	end
end)

local function write(rec: any, moved: boolean?)
	if not use_db then
		store.set(rec.key, { x = rec.x, y = rec.y, z = rec.z, ped = rec.ped, preset = rec.preset,
			outfit = rec.outfit })
		return
	end
	db.run("INSERT INTO players(owner,x,y,z,ped,preset,outfit) VALUES(?,?,?,?,?,?,?) "
		.. "ON CONFLICT(owner) DO UPDATE SET x=excluded.x, y=excluded.y, z=excluded.z, ped=excluded.ped, "
		.. "preset=excluded.preset, outfit=excluded.outfit",
		{ rec.key, null(rec.x), null(rec.y), null(rec.z), null(rec.ped), null(rec.preset),
			null(rec.outfit and json.encode(rec.outfit)) }, function(_: any, err: any)
		if err then
			print("record not saved: " .. tostring(err))
		elseif moved then
			-- Only retire the original after the database confirms the write.
			store.set(rec.key, nil)
		end
	end)
end

-- `done(rec)` once the record of `key` is read; a new one if there is none.
local function load(key: string, done: (any) -> ())
	local old = store.get(key)
	local function from(saved: any, move: boolean)
		local rec = { key = key }
		if type(saved) == "table" then
			rec.x, rec.y, rec.z = saved.x, saved.y, saved.z
			rec.ped, rec.preset, rec.outfit = saved.ped, saved.preset, saved.outfit
			rec.found = true
		end
		if move then
			-- From store.json into the database, once.
			write(rec, true)
		end
		done(rec)
	end
	if not use_db then
		return from(old, false)
	end
	db.one("SELECT x,y,z,ped,preset,outfit FROM players WHERE owner=?", { key }, function(row: any, err: any)
		if err then
			return print("record not read: " .. tostring(err))
		end
		if not row then
			return from(old, old ~= nil)
		end
		local outfit = value(row.outfit)
		from({ x = value(row.x), y = value(row.y), z = value(row.z), ped = value(row.ped),
			preset = value(row.preset), outfit = if outfit then json.decode(outfit) else nil }, false)
	end)
end

local function save(id: number)
	local p = player(id)
	local rec = recs[id]
	if not ready[id] or not rec or not p or not p.pos or p.zone ~= 0 then
		return
	end
	local moved = not rec.x or (p.pos.x - rec.x) ^ 2 + (p.pos.y - rec.y) ^ 2 + (p.pos.z - rec.z) ^ 2 > 1
	if moved or rec.dirty then
		rec.x, rec.y, rec.z, rec.dirty = p.pos.x, p.pos.y, p.pos.z, nil
		write(rec)
	end
end

local function hello(src: number)
	local p = player(src)
	if not p or p.zone ~= 0 or recs[src] or type(p.key) ~= "string" or p.key == "" then
		return
	end
	if use_db == nil then
		-- The tables are still being made.
		set_timeout(500, function()
			hello(src)
		end)
		return
	end
	local key = p.key
	load(key, function(rec: any)
		local now_p = player(src)
		if not now_p or now_p.key ~= key or recs[src] then
			return
		end
		recs[src] = rec
		-- The clothes it has are kept until the game says they are on.
		rec.held = rec.outfit ~= nil and not rec.ped
		net.emit(src, "save:restore", if rec.found
			then { x = rec.x, y = rec.y, z = rec.z, ped = rec.ped, preset = rec.preset, outfit = rec.outfit }
			else false)
	end)
end
net.on("save:hello", hello)

-- What the player's own character wears, as the game reads it.
local function outfit_of(look: any): any
	if type(look) ~= "table" or type(look.items) ~= "table" or #look.items == 0 or #look.items > 32 then
		return nil
	end
	local items = {}
	for _, item in look.items do
		local h = hex(if type(item) == "number" then string.format("%x", item) else item, 16)
		if not h then
			return nil
		end
		table.insert(items, h)
	end
	local variants = {}
	if type(look.variants) == "table" then
		for i, pair in look.variants do
			if i > 32 or type(pair) ~= "table" then
				break
			end
			local item, variant = hex(pair[1], 16), hex(pair[2], 16)
			if item and variant then
				table.insert(variants, { item, variant })
			end
		end
	end
	return { items = items, variants = variants }
end

-- Sent by the player's game once it put them back, and when their look
-- changes: saving starts with the first.
net.on("save:look", function(src: number, look: any)
	local rec = recs[src]
	if not rec or type(look) ~= "table" then
		return
	end
	ready[src] = true
	if look.dressed == true then
		rec.held = nil
	end
	rec.ped = hex(look.ped, 16)
	rec.preset = if rec.ped then hex(look.preset, 8) else nil
	-- Clothes are kept for the player's own character only, and not while a
	-- death has taken off what was put on.
	if rec.ped then
		rec.outfit = nil
	elseif not rec.held then
		rec.outfit = outfit_of(look.outfit) or rec.outfit
	end
	rec.dirty = true
end)

on("player_died", function(p: any)
	local rec = recs[p.id]
	if rec and rec.outfit and not rec.ped then
		rec.held = true
	end
end)

on("player_respawned", function(p: any)
	local rec = recs[p.id]
	if rec and rec.held and rec.outfit then
		net.emit(p.id, "save:dress", rec.outfit)
	end
end)

-- Games from before 194 send only the ped.
net.on("save:ped", function(src: number, ped: any)
	local rec = recs[src]
	if rec then
		ready[src] = true
		local model = hex(ped, 16)
		if model ~= rec.ped then rec.preset = nil end
		if model then rec.outfit, rec.held = nil, nil end
		rec.ped = model
		rec.dirty = true
	end
end)

set_interval(EVERY, function()
	for _, p in players() do
		save(p.id)
	end
end)

on("player_left", function(p: any)
	-- Where they were is from the last save; what changed since is kept.
	local rec = recs[p.id]
	if rec and ready[p.id] and rec.dirty then
		rec.dirty = nil
		write(rec)
	end
	recs[p.id] = nil
	ready[p.id] = nil
end)

on("resource_stopping", function()
	for id in recs do
		save(id)
	end
end)
