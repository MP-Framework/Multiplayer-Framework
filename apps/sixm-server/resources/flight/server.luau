-- FLIGHT from=<player> id=<report> why=<kind_reason> n=<line> <text>, from mods/sixm recorder.rs.
local count: {[number]: number} = {}
net.on("sixm:flight", function(src: number, id: any, why: any, n: any, text: any)
	if type(id) ~= "string" or type(why) ~= "string" or type(n) ~= "string" or type(text) ~= "string" then
		return
	end
	if #id > 16 or #why > 40 or #n > 3 or #text > 400 then
		return
	end
	if not string.match(id, "^%x+$") or not string.match(why, "^[%w_]+$") or not string.match(n, "^%d+$") then
		return
	end
	if not string.match(text, "^[%w_=%.%-,:| ]+$") then
		return
	end
	-- A few reports a run (450 lines each), not a stream.
	count[src] = (count[src] or 0) + 1
	if count[src] > 2500 then
		return
	end
	print("FLIGHT from=" .. src .. " id=" .. id .. " why=" .. why .. " n=" .. n .. " " .. text)
end)
