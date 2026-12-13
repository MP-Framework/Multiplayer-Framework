-- Old clients have no equipment bridge; never attempt a native fallback.
local choices = {}
local pending = false
local function publish(names, admin)
    if type(ui.page) ~= "function" or type(weapon_step) ~= "function" then return end
    choices = {}
    local rows = {}
    if type(names) == "table" then
        for _, name in names do
            local id = "item_" .. name
            choices[id] = name
            table.insert(rows, {id=id, label=name, admin=admin})
        end
    end
    if #rows == 0 then ui.page(nil) return end
    choices.ammo = "@ammo"
    table.insert(rows, {id="ammo", label="Check ammo availability", admin=admin})
    ui.page({title="Weapons", rows=rows})
end
net.on("weapons:page", publish)
on("menu_select", function(id)
    if choices[id] then net.emit("weapons:pick", choices[id]) end
end)
on("resource_started", function()
    net.emit("weapons:list")
    set_interval(30000, function() net.emit("weapons:list") end)
end)
local function step(key)
    local result = weapon_step(key)
    pending = result == "waiting"
    if not pending then ui.notify(result) end
end
net.on("weapons:apply", function(key)
    if type(weapon_step) ~= "function" then ui.notify("Update SixM to use equipment.") return end
    if not pending and key == "362c337e" then step(key) end
end)
on("tick", function() if pending then step(nil) end end)
