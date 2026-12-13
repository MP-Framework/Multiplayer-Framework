-- One public race. Hosts edit a draft; racers only change their own entry.
local track, startAt, deadline
local racers, results, cooldown, story = {}, {}, {}, {}
local previous = "No results yet."

local function count(t)
    local n = 0
    for _ in pairs(t) do n += 1 end
    return n
end

local function bounded(x)
    return type(x) == "number" and math.abs(x) < 100000
end

local function valid(p)
    return type(p) == "table" and bounded(p.x) and bounded(p.y) and bounded(p.z)
end

local function distance(a, b)
    return math.sqrt((a.x-b.x)^2 + (a.y-b.y)^2 + (a.z-b.z)^2)
end

local function validTrack(t)
    if type(t) ~= "table" or #t < 2 or #t > 32 or count(t) ~= #t then return false end
    for i = 1, #t do
        if not valid(t[i]) or (i > 1 and distance(t[i-1], t[i]) < 40) then return false end
    end
    return true
end

local function sample(id)
    if story[id] or type(driving_sample) ~= "function" then return end
    local p = driving_sample(id)
    if valid(p) then return p end
end

local function leave(id, why)
    if racers[id] then
        racers[id] = nil
        if player(id) then
            net.emit(id, "race:hud", false)
            if why then notice(id, why) end
        end
    end
end

local function close()
    if startAt then
        table.sort(results, function(a,b)
            return a.ms < b.ms or (a.ms == b.ms and a.id < b.id)
        end)
        local list = {}
        for i, r in ipairs(results) do
            list[i] = string.format("#%d %.3fs", r.id, r.ms/1000)
        end
        previous = #list > 0 and table.concat(list, " | ") or "Nobody finished."
    end
    track, startAt, deadline, results = nil, nil, nil, {}
end

local function action(id, op, name)
    if id <= 0 or not player(id) or now() < (cooldown[id] or 0) then return end
    cooldown[id] = now() + 0.4
    if op == "mark" and (not track or not is_admin(id)) then return end
    if op == "results" then return notice(id, previous) end
    if op == "leave" then return leave(id, "You left the race.") end
    local admin = is_admin(id)
    if admin and op == "cancel" then
        for who in pairs(racers) do leave(who, "Race cancelled.") end
        return close()
    end
    if startAt then return notice(id, "Race underway. Try /race results later.") end
    local p = sample(id)
    if not p then return notice(id, "Drive in the main free roam world first.") end
    if op == "join" then
        if not track or #track < 2 then return notice(id, "Wait for a track.") end
        if distance(p, track[1]) > 15 then return notice(id, "Meet the host at the start.") end
        if count(racers) >= 12 then return notice(id, "Race full.") end
        racers[id] = {run=p.run, gate=2}
        return notice(id, "Joined. Stay at the start until Go.")
    end
    if not admin then return notice(id, "Try /race join, leave or results.") end
    if op == "start" then
        if not next(racers) then return notice(id, "Use /race join at the start first.") end
        startAt = now() + 3
        deadline = startAt + 900
        return
    end
    if next(racers) then return notice(id, "Start or cancel the race first.") end
    if op == "create" then
        track, deadline = {}, now() + 1800
        return notice(id, "Press F7 at the start, then each checkpoint and the finish.")
    end
    if op == "mark" and track then
        if #track >= 32 then return notice(id, "Track full.") end
        if #track > 0 and distance(track[#track],p) < 40 then
            return notice(id, "Drive farther from the last point.")
        end
        table.insert(track, {x=p.x,y=p.y,z=p.z})
        return notice(id, "Point saved: " .. #track)
    end
    if op == "load" or op == "save" then
        if type(name) ~= "string" or #name > 20 or not name:match("^[a-z0-9_-]+$") then
            return notice(id, "Use a short name with lowercase letters or digits.")
        end
        local tracks = store.get("tracks")
        if tracks == nil then tracks = {} end
        if type(tracks) ~= "table" then return notice(id, "Cannot read tracks.") end
        if op == "load" then
            if not validTrack(tracks[name]) then return notice(id, "No usable track by that name.") end
            track, deadline = tracks[name], now() + 1800
            return notice(id, "Track loaded. Meet at the start.")
        end
        if not validTrack(track) then return notice(id, "Mark a start and finish first.") end
        if not tracks[name] and count(tracks) >= 20 then return notice(id, "Reuse an existing name.") end
        tracks[name] = track
        local ok = pcall(store.set, "tracks", tracks)
        return notice(id, ok and "Track saved." or "Save failed. Check storage.")
    end
    notice(id, "Use /race create or /race load with a name.")
end

register_command("race", function(id,args) action(id,args[1],args[2]) end, {help="join, leave or results"})
net.on("race:action", function(id,op) action(id,op,nil) end)
net.on("sixm:mode", function(id,value)
    story[id] = value == true
    if story[id] then leave(id, "Race ended for story mode.") end
end)
on("player_left", function(p)
    racers[p.id], cooldown[p.id], story[p.id] = nil, nil, nil
end)

local function step(id, r, t)
    local p = sample(id)
    if not p or p.run ~= r.run then return leave(id, "Race ended. Stay in the driver's seat.") end
    if not r.go and distance(p,track[1]) > 15 then return leave(id, "Left the starting area.") end
    if not startAt then return end
    if t < startAt then
        local n = math.ceil(startAt-t)
        if r.count ~= n then
            r.count = n
            net.emit(id,"race:hud","Ready: " .. n)
        end
        return
    end
    if not r.go then
        r.go = true
        notice(id, "Go!")
    end
    if distance(p,track[r.gate]) <= 12 then
        r.gate += 1
        if r.gate > #track then
            local ms = math.floor((t-startAt)*1000)
            table.insert(results,{id=id,ms=ms})
            return leave(id,string.format("Finished in %.3fs. Use /race results after the race.", ms/1000))
        end
    end
    if r.sent ~= r.gate or t >= r.refresh then
        r.sent, r.refresh = r.gate, t+1
        net.emit(id,"race:hud","Gate " .. r.gate .. "/" .. #track,track[r.gate])
    end
end

set_interval(100,function()
    if not track then return end
    local t = now()
    if t >= deadline then
        for id in pairs(racers) do leave(id,"Race expired.") end
        return close()
    end
    for id,r in pairs(racers) do step(id,r,t) end
    if startAt and not next(racers) then close() end
end)
