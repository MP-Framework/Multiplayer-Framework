-- Disposable fixture only. Console chooses the two peers. Nothing starts on join.
local owner, guest, car, mode, stage, original, epoch
local seen, counts = {}, {PASS=0, FAIL=0, SKIP=0}
local function row(name, ok, why)
    local result = if ok == nil then "SKIP" elseif ok then "PASS" else "FAIL"
    counts[result] += 1
    print("modtest", result, name, why)
end

local function finish()
    if stage == "done" then return end
    stage = "done"
    if guest and player(guest) and player(guest).zone ~= original then
        row("restore", set_zone(guest, original), "return to starting zone")
    end
    print("modtest TOTAL", counts.PASS, counts.FAIL, counts.SKIP)
    execute("stop modtest") -- the outside observer verifies actual removal
end
local function fail(why)
    row("sequence", false, why)
    finish()
end

-- Extend with {name, probe, description}. Return nil only for unavailable APIs.
local cases = {
    {"store", function()
        if not store then return nil end
        store.set("sample", 1)
        local one = store.get("sample")
        store.set("sample", 2)
        local two = store.get("sample")
        store.set("sample", nil)
        return one == 1 and two == 2 and store.get("sample") == nil
    end, "write read change remove"},
    {"json", function() return json.decode(json.encode({n=2})).n == 2 end, "round trip"},
    {"invalid-json", function() return not pcall(json.decode, "{") end, "reject incomplete input"},
    {"invalid-model", function()
        if not spawn_car then return nil end
        return spawn_car(owner, "not-hex", {handoff=true}) == nil
    end, "reject non-hex model"},
}
local routed = false
on("weapons:script", function(id, key)
    if stage == "setup" and id == owner and key == "modtest-invalid" then routed = true end
end)

local function spawn()
    car = spawn_car(owner, "3d45e1e69ec09232", {handoff=true})
    return car ~= nil
end

register_command("mtbegin", function(src, args)
    if src ~= 0 or stage then return end
    mode = args[1]
    local list = players()
    if (mode ~= "bots" and mode ~= "live") or #list ~= 1 or not list[1].pos then
        print("need mtbegin bots or mtbegin live with one positioned player")
        return
    end
    owner, original, stage = list[1].id, list[1].zone, "setup"
    print("modtest-start")
    for _, c in ipairs(cases) do
        local ok, result = pcall(c[2])
        if not ok then result = false end
        row(c[1], result, c[3])
    end
    if give_weapon then give_weapon(owner, "modtest-invalid") end
    local start, cancelled = now(), false
    local id = set_timeout(1, function() cancelled = true end)
    clear_timer(id)
    set_timeout(200, function()
        if stage ~= "setup" then return end
        row("timers", now() > start and not cancelled, "delayed and cancelled callbacks")
        row("weapon-route", if give_weapon then routed else nil, "event dispatch only")
        row("weapon-grant", nil, "restricted resource; no inventory receipt")
        if not spawn_car or not remove_object or not set_zone then
            row("lifecycle", nil, "car or zone API unavailable")
            return finish()
        end
        if not spawn() then return fail("first spawn") end
        stage = "waiting"
        print("modtest-ready")
        set_timeout(120000, function() if stage == "waiting" then fail("late join timeout") end end)
    end)
end, {restricted=true})

local names = {"late", "changed", "apart", "back"}
local function ask(i)
    stage, seen = i, {}
    epoch = tostring(now()) .. ":" .. names[i]
    for _, id in ipairs({owner, guest}) do
        net.emit(id, "chat:add", {kind="system", text=epoch})
        net.emit(id, "mt:sample", epoch, i, owner, guest)
    end
    set_timeout(12000, function()
        if stage == i then fail("missing report " .. names[i]) end
    end)
end

register_command("mtpair", function(src)
    if src ~= 0 or stage ~= "waiting" then return end
    local list = players()
    if #list ~= 2 or not player(owner) then return fail("expected original plus one") end
    for _, p in ipairs(list) do
        if p.id ~= owner then
            if p.zone ~= original then return fail("late join not ready") end
            guest = p.id
        end
    end
    ask(1)
end, {restricted=true})

net.on("mt:report", function(src, token, peer, chat, object, checks)
    if type(stage) ~= "number" or token ~= epoch or (src ~= owner and src ~= guest) or seen[src] then return end
    seen[src] = {peer=peer, chat=chat, object=object, checks=checks}
    local a, b = seen[owner], seen[guest]
    if not a or not b then return end
    local i = stage
    local label = names[i]
    local together = i ~= 3
    row(label .. "-peer", a.peer == (if together then guest else 0)
        and b.peer == (if together then owner else 0), "mutual visibility by id")
    row(label .. "-chat", a.chat == epoch and b.chat == epoch, "both received this revision")
    if mode == "bots" then
        row(label .. "-car", a.object == car and b.object == (if together then car else 0),
            "individual model and owner checks; compare observed IDs")
    else
        row(label .. "-car", nil, "no client object-ID getter; observe visually")
    end
    if i == 1 then
        for _, k in ipairs({"page", "invalid-page", "teleport", "waypoint"}) do
            local x = if type(a.checks) == "table" then a.checks[k] else nil
            local y = if type(b.checks) == "table" then b.checks[k] else nil
            local ok = if mode == "bots" or x == "skip" or y == "skip" then nil else x == true and y == true
            if x == false or y == false then ok = false end
            row(k, ok, "paired game API sample; not a visual assertion")
        end
    end
    if i == 4 then
        stage = "leave"
        set_timeout(60000, function() if stage == "leave" then fail("second peer never left") end end)
        print("modtest-leave")
        return
    end
    stage = "transition"
    if i == 1 then
        local old = car
        if not remove_object(old) or not spawn() or old == car then return fail("replace car") end
    else
        local target = if i == 2 then (if original == 0 then 1 else 0) else original
        if not set_zone(guest, target) or player(guest).zone ~= target then return fail("change zone") end
    end
    set_timeout(if mode == "bots" then 200 else 4000, function()
        if stage == "transition" then ask(i+1) end
    end)
end)

on("player_left", function(p)
    if not stage or stage == "done" then return end
    if stage == "leave" and p.id == guest then
        row("leave", player(guest) == nil and player(owner) ~= nil, "late peer gone")
        finish()
    elseif p.id == owner or p.id == guest then fail("early leave") end
end)
