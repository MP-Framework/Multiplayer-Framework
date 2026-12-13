-- Practice only: a car is supplied, but distance counts even on foot.
local jobs, last = {}, {}

register_command("demodeliver", function(id)
    if id == 0 then return end
    local p = player(id)
    if not p or p.zone ~= 0 or not p.pos then return notice(id, "Start in free roam once visible") end
    if jobs[id] then return notice(id, "Finish this delivery first") end
    if last[id] and now() - last[id] < 10 then return notice(id, "Wait ten seconds between starts") end
    last[id] = now()
    if not spawn_car(id, "3d45e1e69ec09232", {handoff=true}) then
        return notice(id, "Car request failed; try later")
    end
    jobs[id] = {start=p.pos, key=p.key, untilTime=now()+90}
    notice(id, "Car requested. Get 60 m away within 90 seconds for one point.")
end)

set_interval(500, function()
    for id, job in pairs(jobs) do
        local p = player(id)
        if not p or p.zone ~= 0 or p.key ~= job.key then
            jobs[id] = nil
        elseif now() >= job.untilTime then
            jobs[id] = nil
            notice(id, "Time up")
        elseif p.pos then
            local x, y = p.pos.x-job.start.x, p.pos.y-job.start.y
            if x*x+y*y >= 60*60 then
                jobs[id] = nil
                local key = "points:" .. job.key
                local score = (store.get(key) or 0) + 1
                local saved = pcall(store.set, key, score)
                notice(id, saved and ("Delivery points: " .. score) or "Save failed; check storage")
            end
        end
    end
end)

on("player_left", function(p)
    jobs[p.id], last[p.id] = nil, nil
end)
