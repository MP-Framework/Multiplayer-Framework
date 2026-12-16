-- Turfs and crew-mates on this player's map, as the server sends them.
local last = ""
net.on("crews:marks", function(list)
	if type(map) ~= "table" or type(map.marks) ~= "function" then return end
	local marks = {}
	for _, m in list or {} do table.insert(marks, {x=m.x, y=m.y, z=m.z, kind="place", label=m.label}) end
	local sig = #marks .. ":" .. (marks[1] and marks[1].label or "")
	for _, m in marks do sig = sig .. math.floor(m.x) .. math.floor(m.y) end
	if sig == last then return end
	last = sig
	map.marks(if #marks > 0 then marks else nil)
end)
