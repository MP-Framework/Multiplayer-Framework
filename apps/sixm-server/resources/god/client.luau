-- Does what the server's god script says, and answers once the game has
-- done it (a game too old for god mode has no `god`, and says so).
local waiting
net.on("god:set", function(want)
	local on = want == true
	if type(god) ~= "function" or type(god_state) ~= "function" then
		waiting = nil
		return net.emit("god:done", on, false)
	end
	god(on)
	waiting = on
end)
on("tick", function()
	if waiting ~= nil and god_state() == waiting then
		net.emit("god:done", waiting, true)
		waiting = nil
	end
end)
on("resource_started", function() net.emit("god:hello") end)
