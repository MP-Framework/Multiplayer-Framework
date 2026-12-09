-- Render only validated scalar metadata. A transport timeout is not a crash.
-- src identifies the REPORTING connection, not the connection during the fault.
-- now() is server-resource uptime, not UTC. The public server adds its log clock.
local conn = {}
local recent = {}
local maxConnections, maxRecent, ttl = 128, 256, 600
local windowStart, total = 0, 0

local function str(v, pattern, max)
    return type(v) == "string" and #v > 0 and #v <= max and string.match(v, pattern) ~= nil
end

local function slots(t)
    local n = 0
    for _ in pairs(t) do n += 1 end
    return n
end

-- Only called for an authenticated, structurally valid report. One shared
-- receive/ACK allowance for both versions, including duplicate reports.
local function allow(src, t)
    if type(src) ~= "number" or src < 0 or src % 1 ~= 0 then return false end
    if t - windowStart >= 60 then windowStart, total = t, 0 end
    if total >= 96 then return false end
    local c = conn[src]
    if not c then
        if slots(conn) >= maxConnections then
            for k,v in pairs(conn) do if t-v.at >= ttl then conn[k]=nil end end
            if slots(conn) >= maxConnections then return false end
        end
        c = {tokens = 4, at = t}
        conn[src] = c
    end
    c.tokens = math.min(4, c.tokens + math.max(0,t-c.at)/15)
    c.at = t
    if c.tokens < 1 then return false end
    c.tokens -= 1
    total += 1
    return true
end

local function remember(key, payload, t)
    for k,v in pairs(recent) do
        if t-v.at >= ttl then recent[k] = nil end
    end
    local prior = recent[key]
    if prior then return if prior.payload == payload then "duplicate" else "conflict" end
    if slots(recent) >= maxRecent then return "full" end -- never ACK an unrecorded event
    recent[key] = {payload=payload, at=t}
    return "new"
end

-- Old clients sent free-text excerpts with no structurally safe boundary.
-- Do not register that receiver or log anything from its arguments.
net.on("sixm:crash2", function(src,...)
    if select("#",...) ~= 2 then return end
    local id,code = ...
    if not str(id,"^%d+$",14) or #id ~= 14 then return end
    if code ~= "unknown" and not (str(code,"^%x+$",8) and #code == 8) then return end
    local t=now()
    if not allow(src,t) then return end
    -- A V2 second-resolution ID is not unique across clients. Scope its
    -- duplicate history to this connection, as the original receiver did.
    local key="2:"..src..":"..id
    local state=remember(key,code,t)
    if state=="new" then print("CRASH from="..src.." id="..id.." n=0 exception="..code) end
    if state=="new" or state=="duplicate" then net.emit(src,"sixm:crashack2",id,code) end
end)

net.on("sixm:fatal1", function(src,...)
    if select("#",...) ~= 8 then return end
    local id,ts,basis,code,mod,off,client,host = ...
    if not str(id,"^[0-9a-f]+$",16) or #id ~= 16 then return end
    if not str(ts,"^%d+$",10) or (#ts > 1 and string.sub(ts,1,1) == "0") then return end
    local seconds=tonumber(ts)
    if not seconds or seconds < 946684800 or seconds >= 4102444800 then return end
    if basis ~= "event" and basis ~= "file" then return end
    if not str(code,"^[0-9a-f]+$",8) or #code ~= 8 then return end
    if mod ~= "sixm" and mod ~= "larp" and mod ~= "title" and mod ~= "unknown" then return end
    if off ~= "none" and not str(off,"^[0-9a-f]+$",8) then return end
    if not str(client,"^%d+$",10) or tonumber(client) > 4294967295 then return end
    if host ~= "unknown" then return end
    local t=now()
    if not allow(src,t) then return end
    -- The same event may be retried after the REPORTING client updated.
    local payload=table.concat({ts,basis,code,mod,off,host},":")
    local state=remember("1:"..id,payload,t)
    if state=="new" then
        print("FATAL1 reporter_conn="..src.." report="..id.." reported_utc_s="..ts.." time_basis="..basis.." code="..code.." module="..mod.." module_off="..off.." reporter_build="..client.." fault_host_build="..host.." prior_play_context=unavailable")
    end
    if state=="new" or state=="duplicate" then net.emit(src,"sixm:fatalack1",id,code) end
end)

on("player_left",function(p)
    conn[p.id]=nil
    -- Connection ids may be reused. V2 keys are connection-local.
    local prefix="2:"..p.id..":"
    for k in pairs(recent) do if string.sub(k,1,#prefix)==prefix then recent[k]=nil end end
end)
