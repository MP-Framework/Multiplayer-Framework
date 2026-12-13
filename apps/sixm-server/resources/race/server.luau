-- Car races. The server owns every race: the track, who is in it, when it
-- starts, which checkpoints each racer has passed, the standings and the
-- finish order. Clients only draw it and say "I reached checkpoint N"; the
-- server checks that against the position it already has for them.
--
-- Point 1 of a track is the start line (the grid forms behind it, facing
-- point 2); points 2..n are the checkpoints, the last one the finish.

local RADIUS = 12          -- metres around a checkpoint, across the ground
local HEIGHT = 15          -- and up or down
local SLACK = 60           -- the server's copy of a position trails the car
local GAP = 20             -- the least distance between two points
local MAX_POINTS = 64
local MAX_RACERS = 16
local COUNTDOWN = 5        -- seconds, unless the host says otherwise (3 to 15)
local FINISH_GRACE = 120   -- seconds the others get once the winner is in
local RUN_LIMIT = 1800     -- a running race ends after this many seconds
local LOBBY_LIMIT = 900    -- an unstarted race ends after this many seconds
local TRACK_NAME = "^[%w_%-]+$"

local race = nil
local serial = 0

local function tell(id, text)
    if id == 0 then print(text) else notice(id, text) end
end

local function valid(n)
    return type(n) == "number" and n == n and math.abs(n) < 100000
end

local function flat(a, b)
    local dx, dy = a.x - b.x, a.y - b.y
    return math.sqrt(dx * dx + dy * dy)
end

local function clean(name)
    local s = tostring(name or ""):sub(1, 24):gsub("[^%w _%-]", "?")
    return s
end

local function clock(ms)
    local t = math.max(0, math.floor(ms / 100))
    return string.format("%d:%02d.%d", t // 600, (t // 10) % 60, t % 10)
end

local function ordinal(n)
    local tail = if n % 100 >= 11 and n % 100 <= 13 then "th"
        else ({"st", "nd", "rd"})[n % 10] or "th"
    return tostring(n) .. tail
end

local function members()
    local out = {}
    if race then
        for _, id in race.order do
            if race.racers[id] then table.insert(out, id) end
        end
    end
    return out
end

local function announce(text)
    for _, id in members() do notice(id, text) end
end

-- Where racer `slot` (1-based, in join order) lines up: two columns behind
-- the start line, facing the first checkpoint.
local function grid(points, slot)
    local a, b = points[1], points[2]
    if not a then return nil end
    local dx, dy = 0, 1
    if b then
        local len = flat(a, b)
        if len > 0.001 then dx, dy = (b.x - a.x) / len, (b.y - a.y) / len end
    end
    local row, col = (slot - 1) // 2, (slot - 1) % 2
    local back, side = 6 + row * 9, if col == 0 then -3.5 else 3.5
    return {x = a.x - dx * back + dy * side, y = a.y - dy * back - dx * side, z = a.z}
end

local function slot_of(id)
    local n = 0
    for _, other in race.order do
        if race.racers[other] then
            n += 1
            if other == id then return n end
        end
    end
    return nil
end

local function send_track(id)
    local r = race
    local pts = {}
    for i, p in r.points do pts[i] = {p.x, p.y, p.z} end
    local g = slot_of(id) and grid(r.points, slot_of(id))
    net.emit(id, "race:track", r.serial, pts, RADIUS, if g then {g.x, g.y, g.z} else false, clean(r.hostName))
end

local function send_tracks()
    for _, id in members() do send_track(id) end
end

-- Finished racers by place, then whoever has passed the most checkpoints,
-- then whoever is closest to their next one.
local function standings()
    local r = race
    local list = {}
    for _, id in members() do
        local me = r.racers[id]
        local p = player(id)
        local left = math.huge
        local target = r.points[me.next]
        if target and p and p.pos and valid(p.pos.x) and valid(p.pos.y) then left = flat(p.pos, target) end
        table.insert(list, {racer = me, left = left})
    end
    table.sort(list, function(a, b)
        local x, y = a.racer, b.racer
        if x.done ~= y.done then return x.done end
        if x.done then return x.place < y.place end
        if x.next ~= y.next then return x.next > y.next end
        if a.left ~= b.left then return a.left < b.left end
        return x.id < y.id
    end)
    local rows = {}
    for i, e in list do
        local me = e.racer
        rows[i] = {id = me.id, name = clean(me.name), place = i, cp = math.max(0, me.next - 2),
            done = me.done, ms = me.ms or false}
    end
    return rows
end

local function send_standings()
    if not race then return end
    local rows = standings()
    for _, id in members() do net.emit(id, "race:standings", race.serial, race.state, rows) end
end

local function finish_race(reason)
    local r = race
    if not r then return end
    if r.state == "running" or r.state == "done" then
        local rows = standings()
        local lines = {}
        for _, row in rows do
            table.insert(lines, if row.done then string.format("%s %s %s", ordinal(row.place), row.name, clock(row.ms))
                else string.format("DNF %s", row.name))
        end
        if #lines > 0 then announce("Race results: " .. table.concat(lines, ", ")) end
        for _, id in members() do net.emit(id, "race:standings", r.serial, "done", rows) end
    end
    for _, id in members() do net.emit(id, "race:end", r.serial, reason) end
    race = nil
end

local function remove_racer(id, why)
    local r = race
    if not r or not r.racers[id] then return end
    r.racers[id] = nil
    if player(id) then net.emit(id, "race:end", r.serial, why) end
    if r.state == "lobby" or r.state == "countdown" then
        if id == r.host then return finish_race("The host left, so the race is off.") end
        send_tracks() -- the grid closes up
    end
    if #members() == 0 then return finish_race("Everyone left.") end
    if r.state == "running" then
        local open = false
        for _, other in members() do
            if not r.racers[other].done then open = true end
        end
        if not open then finish_race("Everyone has finished.") end
    end
end

local function add_racer(id)
    local p = player(id)
    race.racers[id] = {id = id, name = p and p.name or "?", next = 2, done = false}
    table.insert(race.order, id)
    send_track(id)
end

local function finish(id)
    local r = race
    local me = r.racers[id]
    r.finished += 1
    me.done, me.place = true, r.finished
    me.ms = math.floor((now() - r.startAt) * 1000 + 0.5)
    if r.finished == 1 then r.firstAt = now() end
    for _, other in members() do net.emit(other, "race:finish", r.serial, id, clean(me.name), me.place, me.ms) end
    announce(string.format("%s finished %s in %s.", clean(me.name), ordinal(me.place), clock(me.ms)))
    for _, other in members() do
        if not r.racers[other].done then return end
    end
    finish_race("Everyone has finished.")
end

-- Ready to race here: in the game, in the host's part of the world, with a
-- known position.
local function present(p, zone)
    return p and p.pos and valid(p.pos.x) and valid(p.pos.y) and valid(p.pos.z) and (zone == nil or p.zone == zone)
end

local timer = 0
set_interval(250, function()
    local r = race
    if not r then return end
    -- Racers who changed zone or went quiet are out.
    for _, id in members() do
        local p = player(id)
        if not p then
            remove_racer(id, "You left.")
        elseif p.zone ~= r.zone then
            remove_racer(id, "You left the race's part of the world.")
        end
        if race ~= r then return end
    end
    local t = now()
    if r.state == "lobby" and t - r.createdAt > LOBBY_LIMIT then
        return finish_race("Nobody started the race, so it is off.")
    elseif r.state == "countdown" and t >= r.startAt then
        r.state = "running"
        announce("Go!")
    elseif r.state == "running" then
        if t - r.startAt > RUN_LIMIT then return finish_race("Time is up.") end
        if r.firstAt and t - r.firstAt > FINISH_GRACE then return finish_race("Time is up.") end
    end
    timer += 1
    if timer % 4 == 0 then send_standings() end
end)

on("player_left", function(p)
    remove_racer(p.id, "You left.")
end)

on("resource_stopping", function()
    if race then finish_race("Races were turned off on this server.") end
end)

net.on("race:hit", function(src, n, index)
    local r = race
    if not r or r.serial ~= n or r.state ~= "running" or now() < r.startAt then return end
    local me = r.racers[src]
    if not me or me.done then return end
    if index ~= me.next then return net.emit(src, "race:progress", r.serial, me.next, false) end
    local p = player(src)
    local cp = r.points[index]
    if not cp or not present(p, r.zone) or flat(p.pos, cp) > RADIUS + SLACK
        or math.abs(p.pos.z - cp.z) > HEIGHT + SLACK then
        return net.emit(src, "race:progress", r.serial, me.next, false)
    end
    me.next += 1
    if me.next > #r.points then return finish(src) end
    net.emit(src, "race:progress", r.serial, me.next, true)
end)

local HELP = "Use /race new, /race cp, /race undo, /race join, /race start [seconds], /race leave, /race end, "
    .. "/race save <name>, /race load <name>, /race tracks or /race status."

local function status(src)
    local r = race
    if not r then return tell(src, "No race is open. /race new makes one.") end
    local names = {}
    for _, id in members() do table.insert(names, clean(r.racers[id].name)) end
    tell(src, string.format("Race by %s: %s, %d points, racers: %s.", clean(r.hostName), r.state,
        #r.points, if #names > 0 then table.concat(names, ", ") else "none"))
end

local function host_only(src)
    if not race then tell(src, "No race is open. /race new makes one.") return false end
    if src ~= race.host and not is_admin(src) then tell(src, "Only the race's host can do that.") return false end
    if race.state ~= "lobby" then tell(src, "The race has already started.") return false end
    return true
end

local function add_point(src, pos)
    local r = race
    if #r.points >= MAX_POINTS then return tell(src, string.format("A track has at most %d points.", MAX_POINTS)) end
    local last = r.points[#r.points]
    if last and flat(last, pos) < GAP then
        return tell(src, string.format("Too close to the last point: keep %d m apart.", GAP))
    end
    table.insert(r.points, {x = pos.x, y = pos.y, z = pos.z})
    send_tracks()
    tell(src, if #r.points == 1 then "Start line set. Drive on and add checkpoints with /race cp."
        else string.format("Checkpoint %d added.", #r.points - 1))
end

local commands = {}

function commands.new(src)
    local p = player(src)
    if not present(p) then return tell(src, "Join the server and be in the world to host a race.") end
    if race and race.host ~= src and not is_admin(src) then
        return tell(src, string.format("%s is hosting a race. /race join, or wait for it to end.", clean(race.hostName)))
    end
    if race then finish_race("The host started a new race.") end
    serial += 1
    race = {serial = serial, host = src, hostName = p.name, zone = p.zone, points = {}, racers = {}, order = {},
        state = "lobby", createdAt = now(), finished = 0}
    add_racer(src)
    tell(src, "Race made. /race cp here sets the start line; then drive and /race cp at each checkpoint. "
        .. "Others can /race join. /race start when ready.")
    for _, other in players() do
        if other.id ~= src and other.zone == p.zone then
            notice(other.id, string.format("%s is hosting a race. /race join to take part.", clean(p.name)))
        end
    end
end

function commands.cp(src, args)
    if not host_only(src) then return end
    if #args >= 4 then
        local x, y, z = tonumber(args[2]), tonumber(args[3]), tonumber(args[4])
        if not (valid(x) and valid(y) and valid(z)) then return tell(src, "Use /race cp, or /race cp <x> <y> <z>.") end
        return add_point(src, {x = x, y = y, z = z})
    end
    local p = player(src)
    if not present(p, race.zone) then return tell(src, "Your position isn't known yet. Try again in a moment.") end
    add_point(src, p.pos)
end

function commands.undo(src)
    if not host_only(src) then return end
    if #race.points == 0 then return tell(src, "The track has no points.") end
    table.remove(race.points)
    send_tracks()
    tell(src, string.format("Removed. The track has %d points.", #race.points))
end

function commands.join(src)
    local r = race
    if not r then return tell(src, "No race is open. /race new makes one.") end
    if r.racers[src] then return tell(src, "You are already in this race.") end
    if r.state ~= "lobby" then return tell(src, "This race has started. Wait for the next one.") end
    if not present(player(src), r.zone) then return tell(src, "You need to be in the same part of the world as the host.") end
    if #members() >= MAX_RACERS then return tell(src, string.format("The race is full (%d racers).", MAX_RACERS)) end
    add_racer(src)
    announce(string.format("%s joined the race.", clean(player(src).name)))
end

function commands.leave(src)
    if not race or not race.racers[src] then return tell(src, "You are not in a race.") end
    local name = clean(race.racers[src].name)
    remove_racer(src, "You left the race.")
    if race then announce(string.format("%s left the race.", name)) end
end

function commands.start(src, args)
    if not host_only(src) then return end
    local r = race
    if #r.points < 2 then return tell(src, "A race needs a start line and at least one checkpoint.") end
    local seconds = COUNTDOWN
    if args[2] then
        seconds = tonumber(args[2])
        if not seconds or seconds % 1 ~= 0 or seconds < 3 or seconds > 15 then
            return tell(src, "The countdown is 3 to 15 seconds.")
        end
    end
    r.state = "countdown"
    r.startAt = now() + seconds
    for _, id in members() do net.emit(id, "race:countdown", r.serial, seconds * 1000) end
    announce(string.format("The race starts in %d seconds.", seconds))
end

commands["end"] = function(src)
    if not race then return tell(src, "No race is open.") end
    if src ~= 0 and src ~= race.host and not is_admin(src) then return tell(src, "Only the race's host can end it.") end
    finish_race("The race was called off.")
    tell(src, "Race ended.")
end

function commands.save(src, args)
    if not race then return tell(src, "No race is open.") end
    if src ~= race.host and not is_admin(src) then return tell(src, "Only the race's host can save its track.") end
    local name = string.lower(args[2] or "")
    if #name == 0 or #name > 24 or not name:match(TRACK_NAME) then
        return tell(src, "Name it with up to 24 letters, digits, - or _.")
    end
    if #race.points < 2 then return tell(src, "A track needs a start line and at least one checkpoint.") end
    local pts = {}
    for i, p in race.points do pts[i] = {p.x, p.y, p.z} end
    local tracks = store.get("tracks") or {}
    tracks[name] = pts
    store.set("tracks", tracks)
    tell(src, string.format("Saved track %s (%d checkpoints).", name, #pts - 1))
end

function commands.load(src, args)
    if not host_only(src) then return end
    local name = string.lower(args[2] or "")
    local pts = (store.get("tracks") or {})[name]
    if type(pts) ~= "table" or #pts < 2 then return tell(src, "No track by that name. /race tracks lists them.") end
    local loaded = {}
    for i, p in pts do
        if type(p) ~= "table" or not (valid(p[1]) and valid(p[2]) and valid(p[3])) or i > MAX_POINTS then
            return tell(src, "That track is damaged.")
        end
        loaded[i] = {x = p[1], y = p[2], z = p[3]}
    end
    race.points = loaded
    send_tracks()
    tell(src, string.format("Loaded %s: %d checkpoints. /race start when ready.", name, #loaded - 1))
end

function commands.tracks(src)
    local names = {}
    for name in (store.get("tracks") or {}) do table.insert(names, name) end
    table.sort(names)
    tell(src, if #names > 0 then "Tracks: " .. table.concat(names, ", ") else "No saved tracks yet.")
end

commands.status = status

register_command("race", function(src, args)
    local verb = string.lower(args[1] or "status")
    local f = commands[verb]
    if not f then return tell(src, HELP) end
    if src == 0 and verb ~= "status" and verb ~= "end" and verb ~= "tracks" then
        return tell(src, "From the console: race status, race end or race tracks.")
    end
    f(src, args)
end, {help = "car races: /race new, cp, undo, join, start [seconds], leave, end, save, load, tracks, status"})
