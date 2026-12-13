local expires, renderAt = 0, 0
local title, gate
local function clear()
    if title then ui.hide("hud") end
    title, gate = nil, nil
end

net.on("race:hud", function(text, point)
    if not text then return clear() end
    title, gate, expires, renderAt = text, point, now()+2, 0
end)

local rows = {
    {id="join", label="Join at the start"},
    {id="leave", label="Leave race"},
    {id="results", label="Last results"},
    {id="mark", label="Mark point", admin=true},
    {id="start", label="Start race", admin=true},
}
on("resource_started", function()
    if type(ui.page) == "function" then ui.page({title="Race",rows=rows}) end
end)
on("menu_select", function(id)
    for _,row in ipairs(rows) do
        if row.id == id then return net.emit("race:action",id) end
    end
end)
on("resource_stopping", clear)
on("tick",function()
    if input.pressed("f7") then net.emit("race:action","mark") end
    if not title then return end
    if now() >= expires then return clear() end
    if now() < renderAt then return end
    renderAt = now()+0.1
    local lines = {{band="title", spans={{0,title}}}}
    if gate then
        local own = me()
        local p = own and player(own.id)
        if p and type(p.pos) == "table" then
            local dx,dy,dz = gate.x-p.pos.x,gate.y-p.pos.y,gate.z-p.pos.z
            local d = math.sqrt(dx*dx+dy*dy+dz*dz)
            local hint = string.format("%.0fm | %s %.0f | %s %.0f", d,
                dx<0 and "W" or "E",math.abs(dx),dy<0 and "S" or "N",math.abs(dy))
            table.insert(lines,{spans={{0,hint}}})
        end
    end
    ui.show("hud",40,lines)
end)
