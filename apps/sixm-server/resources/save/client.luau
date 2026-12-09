--!strict
-- Goes back to the saved place, then the saved ped, then says so. A game too
-- old to be put somewhere (before build 22) is left alone and not saved.

local SETTLE = 4000

local ped: string? = nil
local stage = "waiting"

if teleport then
	set_timeout(SETTLE, function()
		net.emit("save:hello")
	end)
end

net.on("save:restore", function(saved: any)
	if type(saved) == "table" then
		teleport.to(saved.x, saved.y, saved.z)
		ped = saved.ped
		stage = "moving"
	else
		stage = "ready"
	end
end)

set_interval(2000, function()
	if stage == "moving" and not teleport.busy() then
		if ped then
			skin.set(ped)
		end
		-- The ped takes a moment: saving starts after it.
		stage = "changing"
		set_timeout(12000, function()
			stage = "ready"
			ui.notify("welcome back", 4000)
		end)
	elseif stage == "ready" then
		net.emit("save:ped", skin.current() or false)
	end
end)
