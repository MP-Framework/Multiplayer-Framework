-- Host choice: admins, everyone or nobody. Unknown values deny all.
local access = "admins"
local names, ids, used, opened = {}, {}, {}, {}
for line in weapon_list:gmatch("[^\r\n]+") do
    local name, key = line:match("^([a-z0-9_-]+)%s+(%x+)%s*$")
    -- Only IDs verified on this title, never arbitrary numbers from a player.
    assert(name and #name <= 40 and key == "362c337e" and not ids[name] and #names < 99,
        "Invalid or unverified entry in weapons.txt")
    table.insert(names, name)
    ids[name] = key
end
assert(#names > 0, "Empty weapons.txt")
table.sort(names)

local function allowed(id)
    return access == "everyone" or (access == "admins" and is_admin(id))
end

local function say(id, text)
    net.emit(id, "chat:add", {kind="system", text=text})
end

local function request(id, query, ammo)
    if type(id) ~= "number" or id <= 0 or id > 4294967295 or id % 1 ~= 0 then return end
    local p = player(id)
    if not p then return end
    local t = now()
    if used[id] and t - used[id] < 2 then return end
    used[id] = t
    if not allowed(id) then return say(id, "Equipment is restricted here.") end
    if not p.pos then return say(id, "Wait until you have joined.") end
    if ammo then return say(id, "Ammo refill is not verified on this build. Nothing changed.") end
    if type(query) ~= "string" or #query > 40 then return say(id, "Use /weapon and a short name.") end
    query = query:lower()
    local key = ids[query]
    if not key then
        local matches = {}
        for _, name in names do
            if name:find(query, 1, true) then table.insert(matches, name) end
        end
        if #matches == 0 then return say(id, "No match. /weapon lists names.") end
        if query == "" or #matches > 1 then
            local prefix = if query == "" then "Choose /weapon name: " else "Several matches: "
            return say(id, prefix .. table.concat(matches, ", ", 1, math.min(5, #matches))
                .. (if #matches > 5 then " (narrow the search)" else ""))
        end
        key = ids[matches[1]]
    end
    net.emit(id, "weapons:apply", key)
end

register_command("weapon", function(id, args)
    request(id, if #args > 1 then false else args[1] or "", false)
end, {help="List or choose equipment: /weapon [name]"})
register_command("ammo", function(id) request(id, "", true) end,
    {help="Check refill availability"})
-- Local server events only. Clients cannot supply a target.
on("weapons:script", function(id, name) request(id, name, false) end)
net.on("weapons:list", function(id, ...)
    if select("#", ...) ~= 0 or not id or id <= 0 or not player(id) then return end
    local t = now()
    if opened[id] and t - opened[id] < 1 then return end
    opened[id] = t
    net.emit(id, "weapons:page", if allowed(id) then names else {}, access == "admins")
end)
net.on("weapons:pick", function(id, key, ...)
    if select("#", ...) ~= 0 or type(key) ~= "string" or #key > 40 then return end
    if key == "@ammo" then request(id, "", true)
    elseif ids[key] then request(id, key, false) end
end)
on("player_left", function(p) opened[p.id], used[p.id] = nil, nil end)
