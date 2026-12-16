-- Marks the server's car dealers on this player's map.
net.on("garage:dealers", function(list)
	if type(map) ~= "table" or type(map.marks) ~= "function" then return end
	local marks = {}
	for _, d in list or {} do
		table.insert(marks, {x=d.x, y=d.y, z=d.z, kind="place", label=string.sub("Cars: " .. d.name, 1, 32), icon="blip_car"})
	end
	map.marks(if #marks > 0 then marks else nil)
end)
on("resource_started", function() net.emit("garage:hello") end)
