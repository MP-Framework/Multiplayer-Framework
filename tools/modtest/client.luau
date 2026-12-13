local chat
net.on("chat:add", function(line)
    if type(line) == "table" and line.kind == "system" then chat = line.text end
end)
local probes = {
    page = function()
        if not ui or not ui.page then return "skip" end
        return ui.page({title="Modtest", rows={{id="sample", label="Late join"}}})
    end,
    ["invalid-page"] = function()
        if not ui or not ui.page then return "skip" end
        return ui.page({title="Modtest", rows={}}) == false
    end,
    teleport = function()
        if not teleport or not teleport.busy or not teleport.to then return "skip" end
        return type(teleport.busy()) == "boolean" and not pcall(teleport.to, 100001, 0, 0)
    end,
    waypoint = function()
        if not waypoint then return "skip" end
        local x,y,z = waypoint()
        if not x then return "skip" end
        return type(x) == "number" and type(y) == "number" and type(z) == "number"
    end,
}
net.on("mt:sample", function(token, i, first, second)
    set_timeout(1000, function()
        local self = me()
        if not self then return end
        local other = if self.id == first then second else first
        local result = {}
        if i == 1 then
            for k, f in pairs(probes) do
                local ok, v = pcall(f)
                result[k] = if ok then v else false
            end
        end
        net.emit("mt:report", token, if player(other) then other else 0, chat or "", -1, result)
    end)
end)
