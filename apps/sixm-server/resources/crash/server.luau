-- CRASH from=<player> id=<crash> n=<line> <text>, one per line sent by mods/sixm crash.rs.
local count: {[number]: number} = {}
net.on("sixm:crash", function(src: number, id: any, n: any, text: any)
	if type(id) ~= "string" or type(n) ~= "string" or type(text) ~= "string" then
		return
	end
	if #id > 16 or #n > 3 or #text > 400 or not string.match(id, "^%x+$") or not string.match(n, "^%d+$") then
		return
	end
	-- A game may send a crash or two a run, not a stream.
	count[src] = (count[src] or 0) + 1
	if count[src] > 300 then
		return
	end
	print("CRASH from=" .. src .. " id=" .. id .. " n=" .. n .. " " .. text)
end)

-- V2: one validated metadata record; the original endpoint remains for old clients.
-- Store only the most recent report per connected player, never raw log fragments.
local accepted: {[number]: string} = {}
net.on("sixm:crash2", function(src: number, id: any, code: any)
    if type(id) ~= "string" or #id ~= 14 or not string.match(id, "^%d+$") then return end
    if type(code) ~= "string" or not (code == "unknown" or (#code == 8 and string.match(code, "^%x+$"))) then return end
    local key = id .. ":" .. code
    if accepted[src] ~= key then
        count[src] = (count[src] or 0) + 1
        if count[src] > 300 then return end
        print("CRASH from=" .. src .. " id=" .. id .. " n=0 exception=" .. code)
        accepted[src] = key
    end
    net.emit(src, "sixm:crashack2", id, code)
end)

on("player_left", function(p)
    accepted[p.id] = nil
    count[p.id] = nil
end)
