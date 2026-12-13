-- Draws the race the server runs and tells it when this car reaches its next
-- checkpoint. The server checks every claim, keeps the standings and decides
-- the finish order; nothing here is trusted.
--
-- The checkpoints are the game's own map markers, made by the client host
-- through `race.marks`. A client without it still races, with the distance
-- to the next checkpoint in the HUD panel.

local engine = type(race) == "table" and type(race.marks) == "function"
local current = nil
local shown = ""
local lastHud = -1
local lastCount = nil

local function mine()
    local m = me()
    local p = m and player(m.id)
    return p and p.pos
end

local function flat(a, b)
    local dx, dy = a.x - b.x, a.y - b.y
    return math.sqrt(dx * dx + dy * dy)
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

-- What the map should show: before the start, your grid spot and the first
-- checkpoint; while racing, the next checkpoint and the one after it.
local function wanted(r)
    local out = {}
    local pts = r.points
    local function add(i, kind)
        local p = pts[i]
        if p then
            -- The finish stands as a beam only once it is the one to drive to.
            table.insert(out, {x = p.x, y = p.y, z = p.z, kind = if i == #pts and kind == "next" then "finish" else kind,
                label = if i == #pts then "Finish" else string.format("Checkpoint %d", i - 1)})
        end
    end
    if r.finished then return out end
    if r.state ~= "running" then
        if r.grid then table.insert(out, {x = r.grid.x, y = r.grid.y, z = r.grid.z, kind = "grid", label = "Your grid spot"}) end
        if #pts >= 2 then add(2, "next") elseif pts[1] then
            table.insert(out, {x = pts[1].x, y = pts[1].y, z = pts[1].z, kind = "grid", label = "Start line"})
        end
    else
        add(r.next, "next")
        if r.next < #pts then add(r.next + 1, "after") end
    end
    return out
end

local function draw_marks()
    if not engine then return end
    local list = if current then wanted(current) else {}
    local key = ""
    for _, m in list do key ..= string.format("%s %.1f %.1f %.1f;", m.kind, m.x, m.y, m.z) end
    if key == shown then return end
    if race.marks(list) then shown = key end
end

local function hud()
    local r = current
    if not r then return ui.hide("hud") end
    local rows = {{band = "title", spans = {{0, "Race", "heading"}, {14, r.state, "dim"}}}}
    local total = math.max(0, #r.points - 1)
    if r.state == "running" and not r.finished then
        table.insert(rows, {spans = {{0, "Time", "dim"}, {14, clock((now() - r.goAt) * 1000), "value"}}})
    end
    if r.finished then
        table.insert(rows, {spans = {{0, "Finished", "good"}, {14, string.format("%s %s", ordinal(r.finished.place), clock(r.finished.ms)), "good"}}})
    else
        table.insert(rows, {spans = {{0, "Checkpoint", "dim"}, {14, string.format("%d/%d", math.max(0, math.min(r.next - 2, total)), total), "value"}}})
        local pos, target = mine(), r.points[if r.state == "running" then r.next else 2]
        if pos and target then
            table.insert(rows, {spans = {{0, "Next", "dim"}, {14, string.format("%d m", math.floor(flat(pos, target))), "value"}}})
        end
    end
    if r.rows then
        table.insert(rows, {band = "rule", spans = {}})
        for i, row in r.rows do
            if i > 8 then break end
            local right = if row.done then clock(row.ms) else string.format("cp %d", row.cp)
            local who = if row.id == r.me then "accent" else "text"
            table.insert(rows, {spans = {{0, string.format("%d %s", row.place, row.name), who}, {22, right, "dim"}}})
        end
    end
    ui.show("hud", 30, rows)
end

local function clear()
    current, lastCount = nil, nil
    draw_marks()
    ui.hide("hud")
end

local function points(list)
    local out = {}
    if type(list) ~= "table" then return out end
    for i, p in list do
        if type(p) ~= "table" then return {} end
        out[i] = {x = p[1], y = p[2], z = p[3]}
    end
    return out
end

net.on("race:track", function(serial, list, radius, grid, host)
    local m = me()
    if not current or current.serial ~= serial then
        current = {serial = serial, state = "lobby", next = 2, me = m and m.id}
        ui.notify(string.format("You are in %s's race.", tostring(host)), 4000)
    end
    current.points = points(list)
    current.radius = if type(radius) == "number" then radius else 12
    current.grid = if type(grid) == "table" then {x = grid[1], y = grid[2], z = grid[3]} else nil
    draw_marks()
end)

net.on("race:countdown", function(serial, ms)
    local r = current
    if not r or r.serial ~= serial or type(ms) ~= "number" then return end
    -- The server started counting half a round trip before this arrived.
    local session = roster_session()
    local late = if session and type(session.latency) == "number" then session.latency / 2000 else 0
    r.state, r.goAt, r.next = "countdown", now() + ms / 1000 - late, 2
    draw_marks()
end)

net.on("race:progress", function(serial, n, ok)
    local r = current
    if not r or r.serial ~= serial or type(n) ~= "number" then return end
    -- An accepted hit only ever moves us on; a refused one puts us back.
    if ok and n <= r.next then return end
    r.next = n
    draw_marks()
end)

net.on("race:standings", function(serial, state, rows)
    local r = current
    if not r or r.serial ~= serial then return end
    if type(rows) == "table" then r.rows = rows end
    if state == "running" and r.state ~= "running" then
        r.state = "running"
        r.goAt = r.goAt or now()
        draw_marks()
    end
end)

net.on("race:finish", function(serial, id, name, place, ms)
    local r = current
    if not r or r.serial ~= serial then return end
    if id == r.me then
        r.finished = {place = place, ms = ms}
        draw_marks()
        ui.notify(string.format("You finished %s in %s!", ordinal(place), clock(ms)), 8000)
    else
        ui.notify(string.format("%s finished %s.", tostring(name), ordinal(place)), 3000)
    end
end)

net.on("race:end", function(serial, reason)
    if not current or current.serial ~= serial then return end
    clear()
    if type(reason) == "string" and reason ~= "" then ui.notify(reason, 5000) end
end)

on("tick", function()
    local r = current
    if not r then return end
    local t = now()
    if r.state == "countdown" and r.goAt then
        local left = math.ceil(r.goAt - t)
        if left <= 0 then
            r.state = "running"
            ui.notify("GO!", 1500)
            draw_marks()
        elseif left ~= lastCount and left <= 10 then
            lastCount = left
            ui.notify(tostring(left), 900)
        end
    end
    if r.state == "running" and not r.finished then
        local target = r.points[r.next]
        local pos = target and mine()
        if pos and flat(pos, target) <= r.radius and math.abs(pos.z - target.z) <= 15 then
            net.emit("race:hit", r.serial, r.next)
            r.next += 1
            draw_marks()
        end
    end
    if t - lastHud >= 0.2 then
        lastHud = t
        hud()
    end
end)

on("resource_stopping", clear)
