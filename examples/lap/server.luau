-- Two checkpoints: outside a circle, then back to the middle.
local runs = {}

register_command("demolap", function(id)
    if id == 0 then return end
    local p = player(id)
    if not p or p.zone ~= 0 or not p.pos then return notice(id, "Start in free roam once visible") end
    if runs[id] then return notice(id, "Lap already running") end
    runs[id] = {origin=p.pos, key=p.key, started=now(), outbound=true}
    notice(id, "Go 40 m out, then return within 5 m of here. Two minutes.")
end)

set_interval(250, function()
    for id, run in pairs(runs) do
        local p = player(id)
        local elapsed = now()-run.started
        if not p or p.zone ~= 0 or p.key ~= run.key then
            runs[id] = nil
        elseif elapsed >= 120 then
            runs[id] = nil
            notice(id, "Lap expired")
        elseif p.pos then
            local x, y = p.pos.x-run.origin.x, p.pos.y-run.origin.y
            local distance2 = x*x+y*y
            if run.outbound and distance2 >= 40*40 then
                run.outbound = false
                notice(id, "Checkpoint! Come back to the start.")
            elseif not run.outbound and distance2 <= 5*5 then
                runs[id] = nil
                notice(id, string.format("Lap: %.2f seconds", elapsed))
            end
        end
    end
end)

on("player_left", function(p) runs[p.id] = nil end)
