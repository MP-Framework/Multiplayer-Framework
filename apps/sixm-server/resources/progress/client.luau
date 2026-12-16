-- The rank bar at the top of the screen, as GTA Online has it: it shows when
-- XP comes in and fills. Rank ups, finished tasks and /daily use the game's
-- own notices, so they look like the rest of the game. Without them (an old
-- build) or without the page (no WebView2), the server's chat lines say it.

local function page_ok() return type(IsNuiReady) == "function" and IsNuiReady() end
local function notice(kind, title, line, seconds)
	return type(ui) == "table" and type(ui.game_notice) == "function"
		and ui.game_notice(kind, title, line, seconds) == true
end
local last

net.on("progress:rank", function(r)
	if type(r) ~= "table" then return end
	last = r
	if page_ok() then SendNUIMessage({type="fmp-rank", rank=r}) end
	if r.up then notice("big", "RANK UP", "Rank " .. tostring(r.level), 5) end
end)

net.on("progress:task", function(t)
	if type(t) == "table" and type(t.text) == "string" then notice("toast", "Daily task complete", t.text, 6) end
end)

net.on("progress:daily", function(d)
	if type(d) ~= "table" or type(d.tasks) ~= "table" then return end
	local lines = {}
	for _, t in d.tasks do
		if type(t) == "table" then
			table.insert(lines, if t.done then tostring(t.text) .. ": done"
				else string.format("%s: %d/%d", tostring(t.text), t.have or 0, t.count or 0))
		end
	end
	local left = tonumber(d.left) or 0
	notice("tip", string.format("Daily: new in %dh %dm", left // 3600, left % 3600 // 60), string.sub(table.concat(lines, ". "), 1, 200), 10)
end)

on("nui_ready", function()
	if last then SendNUIMessage({type="fmp-rank", rank=last, quiet=true}) end
end)

register_command("rank", function()
	if last and page_ok() then SendNUIMessage({type="fmp-rank", rank=last, peek=true}) end
end, {help="Shows your rank bar: /rank", usage="/rank", details={"shows the rank bar at the top of the screen for a few seconds"}})

on("resource_started", function() net.emit("progress:hello") end)
