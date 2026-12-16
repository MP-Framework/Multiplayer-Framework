-- One account per server player key. The committed snapshot is the only
-- spendable state; ordered mutations always start from the previous commit.
local C = PROGRESS
local ONLINE_EVERY = 600
local function say(id, text) net.emit(id, "chat:add", {kind="system", text=text}) end
local function key_of(id) local p = player(id); return p and p.key end
local function whole(n) return type(n) == "number" and n >= 0 and n <= 9007199254740991 and n % 1 == 0 end
local function today() return os.time() // 86400 end
-- XP needed from level `l` to the next.
local function step_of(l) return C.level_base + C.level_step * (l - 1) end
-- Level and the XP into it, for a total.
local function level_of(xp)
	local l = 1
	while l < C.max_level and xp >= step_of(l) do xp -= step_of(l); l += 1 end
	return l, xp
end

-- The day's three tasks: picked from the list by the day number, so every
-- server and player agrees without keeping anything.
local function tasks_of(day)
	local n = #C.daily
	if n == 0 then return {} end
	local picked, used, seed, tries = {}, {}, day, 0
	while #picked < math.min(3, n) and tries < 1000 do
		tries += 1
		seed = (seed * 1103515245 + 12345) % 2147483648
		local i = seed // 65536 % n + 1
		if not used[i] then used[i] = true; table.insert(picked, C.daily[i]) end
	end
	return picked
end


local ready, accounts, sessions = false, {}, {}
local function available(id)
    local k = sessions[id]
    local a = k and accounts[k]
    if ready and a and a.rec and not a.failed and key_of(id) == k then return a end
end

local function report(id, s, old, why)
    if key_of(id) ~= s.owner then return end
    local rank, into = level_of(s.xp)
    net.emit(id, "wallet:balance", s.cash)
    net.emit(id, "online:notice", {
        cash=s.cash, xp=s.xp, rank=rank, why=why,
        into=into, need=step_of(rank), top=rank >= C.max_level,
        gained=old and s.cash ~= old.cash and s.cash - old.cash or nil,
        rp=old and s.xp ~= old.xp and s.xp - old.xp or nil,
        ranked=old ~= nil and rank > level_of(old.xp),
    })
end

local function statement(query, values) return {query=query,values=values} end
local function write(s, inserting, cars)
    local sql = "INSERT INTO wallets(owner,cash,xp,daily,nick) VALUES(?,?,?,?,?)"
    if not inserting then
        sql ..= " ON CONFLICT(owner) DO UPDATE SET cash=excluded.cash,xp=excluded.xp,daily=excluded.daily,nick=excluded.nick"
    end
    local batch = {statement(sql, {s.owner,s.cash,s.xp,json.encode(s.daily),s.nick or "?"})}
    if cars then
        if not inserting then table.insert(batch,statement("DELETE FROM cars WHERE owner=?", {s.owner})) end
        for slot,c in s.cars do
            table.insert(batch,statement("INSERT INTO cars(owner,slot,model,looks,name,paid) VALUES(?,?,?,?,?,?)",
                {s.owner,slot,c.model,if c.looks then json.encode(c.looks) else db.NULL,c.name,c.paid}))
        end
    end
    return batch
end

local function fail(a)
    if a.rec then
        for id in a.ids do if key_of(id)==a.owner then net.emit(id,"wallet:balance",a.rec.cash) end end
    end
    a.failed = true
    a.queue = {}
    print("online: account unavailable; check database and restart before retrying")
end
local function release(a)
    if not next(a.ids) and not a.busy then accounts[a.owner] = nil end
end
local function drain(a)
    if a.busy or a.failed then return end
    local job = table.remove(a.queue,1)
    if not job then release(a); return end
    local old = a.rec
    local s = table.clone(old)
    s.daily = table.clone(old.daily)
    local d = s.daily
    -- Use string indices so sparse daily completion flags survive JSON.
    if d.day ~= today() then d.day,d.counts,d.done = today(),{},{} end
    d.counts,d.done = table.clone(d.counts or {}),table.clone(d.done or {})
    if not job.change(s) or not whole(s.cash) or not whole(s.xp) then
        if sessions[job.id] == a.owner then say(job.id,"Online transaction refused.") end
        drain(a)
        return
    end
    a.busy = true
    db.transaction(write(s,false,job.cars), function(ok,err)
        a.busy = false
        if not ok or err then fail(a); release(a); return end
        a.rec = s
        for id in a.ids do
            if sessions[id] == a.owner then report(id,s,old,job.why) end
        end
        if job.done and sessions[job.id] == a.owner and key_of(job.id) == a.owner then job.done() end
        drain(a)
    end)
end

local function change(id,why,fn,cars,done)
    local a = available(id)
    if not a or #a.queue >= 32 then return false end
    -- Synchronous debit/garage callers cannot reserve an outdated balance
    -- or trade a stale list. Awards can queue behind an outstanding write.
    if cars and (a.busy or #a.queue > 0) then return false end
    table.insert(a.queue,{id=id,why=why,change=fn,cars=cars,done=done})
    drain(a)
    return not a.failed
end

local function join(p)
    if not p.key or not ready then return end
    local k,id = p.key,p.id
    sessions[id] = k
    local a = accounts[k]
    if a then
        a.ids[id] = true
        if available(id) then report(id,a.rec) end
        return
    end
    a = {owner=k,ids={[id]=true},queue={},busy=true,seen={}}
    accounts[k] = a
    db.one("SELECT cash,xp,daily,nick FROM wallets WHERE owner=?", {k}, function(row,err)
        if err then a.busy=false; fail(a); release(a); return end
        db.all("SELECT model,looks,name,paid FROM cars WHERE owner=? ORDER BY slot", {k}, function(rows,problem)
            a.busy=false
            if problem then fail(a); release(a); return end
            local s = {owner=k,cash=0,xp=0,daily={},cars={},nick=p.name}
            if row then s.cash,s.xp,s.daily = row.cash,row.xp,json.decode(row.daily) end
            for _,c in rows do
                if type(c.looks) == "string" then c.looks=json.decode(c.looks) else c.looks=nil end
                table.insert(s.cars,c)
            end
            a.rec=s
            for who in a.ids do if available(who) then report(who,s) end end
            release(a)
        end)
    end)
end
on("player_joined",join)
on("player_left",function(p)
    local a = accounts[sessions[p.id]]
    sessions[p.id] = nil
    if a then a.ids[p.id]=nil; release(a) end
end)

-- Never open accounts until the staged snapshot is fully committed.
-- Cursor and each owner's rows advance together; restart resumes at cursor.
local function start()
    ready=true
    for _,p in players() do join(p) end
end
local function blocked()
    print("online: database initialization/import failed; economy disabled until restart")
end
local function migrate()
    local count,source = store.get("legacy_count") or 0,store.get("legacy_id") or "empty"
    db.one("SELECT source,cursor_no FROM imports WHERE slot=1",{},function(row,err)
        if err or (row and row.source ~= source) then blocked(); return end
        local function next_record(i)
            if i > count then start(); return end
            local s = store.get("legacy:" .. i)
            if not s or not whole(s.cash) or not whole(s.xp) or #s.cars > 10 then blocked(); return end
            local batch=write(s,true,true)
            table.insert(batch,statement("UPDATE imports SET cursor_no=? WHERE slot=1",{i}))
            db.transaction(batch,function(ok,e)
                if ok and not e then next_record(i+1) else blocked() end
            end)
        end
        if row then next_record(row.cursor_no+1); return end
        db.run("INSERT INTO imports(slot,source,cursor_no) VALUES(1,?,0)",{source},function(_,e)
            if e then blocked() else next_record(1) end
        end)
    end)
end
db.transaction({
    "CREATE TABLE IF NOT EXISTS wallets(owner TEXT PRIMARY KEY, cash BIGINT NOT NULL, xp BIGINT NOT NULL, daily TEXT NOT NULL, nick TEXT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS cars(owner TEXT NOT NULL, slot INTEGER NOT NULL, model TEXT NOT NULL, looks TEXT, name TEXT NOT NULL, paid BIGINT NOT NULL, PRIMARY KEY(owner,slot))",
    "CREATE TABLE IF NOT EXISTS imports(slot INTEGER PRIMARY KEY,source TEXT NOT NULL,cursor_no BIGINT NOT NULL)",
},function(ok,err) if ok and not err then migrate() else blocked() end end)

Online = {}
function Online.hello(id)
    local a=available(id)
    if a then report(id,a.rec) end
end
function Online.balance(id)
    local a=available(id)
    return a and a.rec.cash
end
function Online.cars(id)
    local a=available(id)
    if not a or a.busy then return nil end
    local list={}
    for _,c in a.rec.cars do table.insert(list,table.clone(c)) end
    return list
end
function Online.trade(id,list,delta,why,done)
    local a=available(id)
    if not a or not whole(a.rec.cash+delta) then return false end
    return change(id,why,function(s)
        s.cars=list
        s.cash+=delta
        return true
    end,true,done)
end

local function give(s,xp)
    local before=level_of(s.xp)
    s.xp+=xp
    local after=level_of(s.xp)
    for l=before+1,after do s.cash+=C.level_cash*l end
end
local function did(s,what,n)
    give(s,C.xp[what]*n)
    local d=s.daily
    local tasks=tasks_of(d.day)
    for i,t in tasks do
        local k=tostring(i)
        if t.what ~= what or d.done[k] then continue end
        d.counts[k]=(d.counts[k] or 0)+n
        if d.counts[k] < t.count then continue end
        d.done[k]=true
        give(s,C.daily_xp)
        s.cash+=C.daily_cash
        for j=1,#tasks do if not d.done[tostring(j)] then return end end
        d.streak=if d.last_all == d.day-1 then (d.streak or 0)+1 else 1
        d.last_all=d.day
        local bonus=C.streak_step*math.min(d.streak-1,C.streak_max)
        give(s,C.all_xp+bonus)
        s.cash+=C.all_cash+bonus
    end
end
function Online.earn(id,cash,why,what,extra)
    if not whole(cash) then return false end
    return change(id,why,function(s)
        s.cash+=cash
        if what then did(s,what,1) end
        if extra then did(s,extra,1) end
        return true
    end)
end
local function rank(id)
    local a=available(id)
    if a then return (level_of(a.rec.xp)),a.rec.xp end
end
local function charge(id,n,why)
    local a=available(id)
    if not whole(n) or not a or a.busy or a.rec.cash<n then return false end
    return change(id,why,function(s) s.cash-=n; return true end)
end
provide("balance",Online.balance)
provide("pay",function(id,n,why) return Online.earn(id,n,why) end)
provide("charge",charge)
provide("give_xp",function(id,n,why)
    return whole(n) and change(id,why,function(s) give(s,n); return true end)
end)
provide("rank",rank)
provide("level",rank)
provide("did",function(id,what,n)
    n=n or 1
    return C.xp[what] ~= nil and whole(n) and n>0 and change(id,what,function(s) did(s,what,n); return true end)
end)

local function finish(kind,id,place,total,token)
    if not whole(place) or not whole(total) or total<1 or (kind=="race" and total<2) or place<1 or place>total or type(token)~="string" then return end
    local a=available(id)
    if not a then return end
    local k=kind..":"..token
    if a.seen[k] then return end
    a.seen[k]=true
    if kind=="sprint" then
        if place==1 then Online.earn(id,150+75*(total-1),"Sprint","sprint_win") end
    else
        local prize=if place==1 then 300+100*(total-1) elseif place==2 then 150 elseif place==3 and total>=4 then 75 else 0
        Online.earn(id,prize,"Race","race_finish",if place==1 then "race_win" else nil)
    end
end
on("race:finished",function(id,place,total,_,token) finish("race",id,place,total,token) end)
on("sprint:finished",function(id,place,total,_,token) finish("sprint",id,place,total,token) end)
on("turf:taken",function(id) Online.earn(id,0,"Turf captured","turf_take") end)
on("turf:held",function(id) Online.earn(id,50,"Turf held") end)
-- A bounty is worth more the more kills it was set for, to the one who ends it
-- and to the one who lasts it out.
local function bounty(id,kills,cash,what,why)
    if not whole(kills) then return end
    local b=C.bounty
    local k=math.min(kills,b.max_kills)
    change(id,why,function(s)
        s.cash+=cash+b.kill_cash*k
        did(s,what,1)
        give(s,b.kill_xp*k)
        return true
    end)
end
on("bounty:claimed",function(id,kills) bounty(id,kills,C.bounty.cash,"bounty","Bounty") end)
on("bounty:survived",function(id,kills) bounty(id,kills,C.bounty.survive_cash,"bounty_survived","Bounty survived") end)

-- This game report can only reduce the sender's balance; no grant or reward.
local SPEND_MAX_ONCE,SPEND_MAX_MINUTE=5000000,5000000
local spent={}
set_interval(60000,function()
    local t=now()
    for k,b in spent do if t-b.start>=60 then spent[k]=nil end end
end)
net.on("wallet:spent",function(src,n,what)
    local a=available(src)
    local label=if type(what)=="string" then string.sub(what,1,64):gsub("%c"," ") else "Shop"
    local function refuse(reason)
        print("wallet:spent refused for session "..src..": "..reason.." ("..
            (if type(n)=="number" then tostring(n) else "invalid")..", "..label..")")
        Online.hello(src)
    end
    if not a then return refuse("unavailable") end
    if not whole(n) or n<1 or n>SPEND_MAX_ONCE then return refuse("amount") end
    local t=now()
    local bucket=spent[a.owner] or {start=t,total=0}
    if t-bucket.start>=60 then bucket={start=t,total=0} end
    if bucket.total+n>SPEND_MAX_MINUTE then return refuse("minute limit") end
    if not charge(src,n,label) then return refuse("funds or busy") end
    bucket.total+=n
    spent[a.owner]=bucket
end)

local function load(k)
    local a=accounts[k]
    local d=table.clone(a.rec.daily)
    if d.day~=today() then d.day,d.done,d.counts=today(),{},{} end
    d.counts,d.done=d.counts or {},d.done or {}
    d.streak=d.streak or 0
    d.xp=a.rec.xp
    return d
end
-- Time in the game: one `online` for every 10 minutes.
local since = {}
on("player_left", function(p) since[p.id] = nil end)
local function tick()
	local t = now()
	for _, p in players() do
		since[p.id] = since[p.id] or t
		if t - since[p.id] >= ONLINE_EVERY then
			since[p.id] += ONLINE_EVERY
			Online.earn(p.id,0,"Online","online")
		end
	end
	set_timeout(30000, tick)
end
set_timeout(30000, tick)

register_command("level", function(src)
	if src <= 0 then return print("Use /level in the game.") end
	local k = key_of(src)
	if not k or not available(src) then return end
	local s = load(k)
	local l, into = level_of(s.xp)
	local need = step_of(l)
	local bar = string.rep("#", math.min(20,math.floor(into / need * 20))) .. string.rep("-", 20 - math.min(20,math.floor(into / need * 20)))
	say(src, if l >= C.max_level then string.format("Level %d (the top). %d XP in all.", l, s.xp)
		else string.format("Level %d [%s] %d/%d XP to level %d. %d XP in all.", l, bar, into, need, l + 1, s.xp))
end, {help="Your level and XP: /level", usage="/level", details={"shows your level and how far to the next: earn XP with jobs, races, sprints, turfs and bounties"}})

register_command("daily", function(src)
	if src <= 0 then
		for _, t in tasks_of(today()) do print(string.format(t.text, t.count)) end
		return
	end
	local k = key_of(src)
	if not k or not available(src) then return end
	local s = load(k)
	local left = 86400 - os.time() % 86400
	say(src, string.format("Today's tasks (new ones in %dh %dm), $%d and %d XP each:", left // 3600, left % 3600 // 60, C.daily_cash, C.daily_xp))
	for i, t in tasks_of(s.day) do
		say(src, string.format("%s %s: %d/%d", if s.done[tostring(i)] then "[done]" else "[ ]", string.format(t.text, t.count),
			math.min(s.counts[tostring(i)] or 0, t.count), t.count))
	end
	if s.streak > 0 and s.last_all and s.last_all >= s.day - 1 then
		say(src, string.format("Streak: %d day%s. Do all three again to keep it.", s.streak, if s.streak == 1 then "" else "s"))
	end
end, {help="Today's three tasks: /daily", usage="/daily", details={"shows today's tasks and how far you are: each pays money and XP, all three a bonus that grows with your streak"}})


register_command("top",function(src)
    if not ready then return end
    local tell=function(s) if src>0 then say(src,s) else print(s) end end
    db.all("SELECT nick,xp FROM wallets WHERE xp>0 ORDER BY xp DESC,owner LIMIT 10",{},function(rows,err)
        if err then return tell("Leaderboard unavailable.") end
        if #rows==0 then return tell("Nobody has XP yet.") end
        for i,t in rows do tell(string.format("%d. %s: level %d (%d XP)",i,t.nick,level_of(t.xp),t.xp)) end
    end)
end,{help="The players with the most XP: /top",usage="/top",details={"The ten highest XP totals"}})
