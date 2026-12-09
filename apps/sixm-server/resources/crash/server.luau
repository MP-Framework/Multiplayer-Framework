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
