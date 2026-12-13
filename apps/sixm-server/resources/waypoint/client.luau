local invite, pending, seq = nil, nil, 0

-- The page in F3; an open invitation stands first.
local function publish()
    if type(ui.page) ~= "function" then return end
    local rows = {
        {id="travel",label="Go to my map marker"},
        {id="share",label="Invite everyone to my map marker"},
    }
    if invite then
        table.insert(rows, 1, {id="go",label=("Meet #%d %s"):format(invite.id, invite.label)})
        table.insert(rows, 2, {id="off",label="Decline the invitation"})
    else
        table.insert(rows, {id="off",label="Take my invitations back"})
    end
    ui.page({title="Map marker", rows=rows})
end
local function settle(value)
    invite = value
    publish()
end

local function available()
    return type(waypoint) == "function" and me() and roster_session().mode == "free"
end

net.on("waypoint:invite", function(token, id, label, x, y, z)
    if not available() then return end
    settle({token=token, id=id, label=label, x=x,y=y,z=z, expires=now()+300})
    ui.notify(string.format("#%d %s wants to meet you. F3, Map marker, or /meet go takes you there.", id, label), 12000)
end)

net.on("waypoint:end", function(token)
    if invite and token == invite.token then settle(nil) end
end)

local function request(action, target)
    if not available() then return ui.notify("This needs free roam and the newest SixM.") end
    if teleport.busy() then return ui.notify("You are already on your way.") end
    local x,y,z
    if action == "go" then
        if not invite or now() >= invite.expires then return ui.notify("Nobody has invited you.") end
        x,y,z,target = invite.x,invite.y,invite.z,invite.token
    else
        x,y,z = waypoint()
        if not x then return ui.notify("First set a marker on the pause map (A on a controller).") end
    end
    seq += 1
    if action ~= "share" then pending = {seq=seq, token=target, x=x,y=y,z=z, expires=now()+3} end
    net.emit("waypoint:ask", action, target, seq, x, y, z)
end

-- JSON may round a promoted f32 by a few double ulps. This relative
-- tolerance is below the smallest relative f32 spacing (2^-24).
local function echoed(original, value)
    return type(value) == "number" and math.abs(value-original) <= math.abs(original)*1e-12
end

net.on("waypoint:ok", function(n, token, x, y, z)
    local a = pending
    if not a or n ~= a.seq or token ~= a.token then return end
    pending = nil
    if now() >= a.expires or not available() or teleport.busy() then return end
    if not (echoed(a.x,x) and echoed(a.y,y) and echoed(a.z,z)) then return end
    if token == 0 then
        local px,py,pz = waypoint()
        if px ~= a.x or py ~= a.y or pz ~= a.z then return ui.notify("Your marker has moved. Try again.") end
    elseif not invite or invite.token ~= token or now() >= invite.expires then return end
    if token ~= 0 then settle(nil) end
    teleport.to(a.x,a.y,a.z,true)
end)

local function cancel()
    pending = nil
    settle(nil)
    net.emit("waypoint:off")
end

register_command("tpwp", function() request("travel",0) end, {help="travel to your map marker"})
register_command("meet", function(_,args)
    if #args == 0 then return request("share",0) end
    if #args == 1 then
        if args[1] == "go" then return request("go",0) end
        if args[1] == "off" then return cancel() end
        local id = args[1]:match("^#(%d+)$")
        if id and tonumber(id) > 0 and tonumber(id) <= 4294967295 then return request("share",tonumber(id)) end
    end
    ui.notify("/meet invites everyone to your map marker, /meet #2 one player. /meet go accepts, /meet off ends it.")
end, {help="meet friends at your map marker: /meet [#id, go or off]"})
on("resource_stopping", function() pending, invite = nil, nil end)

on("resource_started", publish)
on("menu_select", function(id)
    if id == "travel" or id == "share" or id == "go" then request(id,0)
    elseif id == "off" then cancel() end
end)
