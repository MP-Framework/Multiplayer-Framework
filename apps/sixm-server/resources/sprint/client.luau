-- Sends this player's map marker when they start a sprint, and shows the
-- finish with the race beam.
net.on("sprint:ask", function()
	local x, y, z = nil, nil, nil
	if type(waypoint) == "function" then x, y, z = waypoint() end
	net.emit("sprint:open", x, y, z)
end)
net.on("sprint:finish", function(f)
	if type(map) == "table" and type(map.marks) == "function" then
		map.marks({{x=f.x, y=f.y, z=f.z, kind="finish", label="Sprint finish"}})
	end
end)
net.on("sprint:go", function(s)
	if type(ui) == "table" and type(ui.notify) == "function" then ui.notify("Sprint starts in " .. s .. " s", 3000) end
end)
net.on("sprint:end", function()
	if type(map) == "table" and type(map.marks) == "function" then map.marks(nil) end
end)
