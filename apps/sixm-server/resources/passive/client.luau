-- Shows the server's safe zones on this player's map. The server decides
-- who can be hurt; this side only draws.
net.on("passive:zones", function(list)
	local marks = {}
	for _, z in list or {} do
		table.insert(marks, {x=z.x, y=z.y, z=z.z, kind="place", label="Safe zone: " .. z.name})
	end
	if type(map) == "table" and type(map.marks) == "function" then
		map.marks(if #marks > 0 then marks else nil)
	end
end)
net.on("passive:state", function(on)
	if type(ui) == "table" and type(ui.notify) == "function" then
		ui.notify(if on then "Passive mode on" else "Passive mode off", 2500)
	end
end)
on("resource_started", function() net.emit("passive:hello") end)
