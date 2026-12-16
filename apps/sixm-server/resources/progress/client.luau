-- The rank bar (GTA Online x Vice City x MP Framework): it slides in at the top
-- when XP comes in, fills, and says a rank up big. /daily also shows a card.
-- Without the page (no WebView2), the chat lines from the server still say it.

local function page_ok() return type(IsNuiReady) == "function" and IsNuiReady() end
local last

net.on("progress:rank", function(r)
	if type(r) ~= "table" then return end
	last = r
	if page_ok() then SendNUIMessage({type="fmp-rank", rank=r}) end
end)
net.on("progress:daily", function(d)
	if type(d) == "table" and page_ok() then SendNUIMessage({type="fmp-daily", daily=d}) end
end)

-- The page may load after the first rank came, or again after it unloaded.
on("nui_ready", function()
	if last then SendNUIMessage({type="fmp-rank", rank=last, quiet=true}) end
end)

-- /rank shows the bar without any XP coming in, like GTA Online.
register_command("rank", function()
	if last and page_ok() then SendNUIMessage({type="fmp-rank", rank=last, peek=true}) end
end, {help="Shows your rank bar: /rank", usage="/rank", details={"shows the rank bar at the top of the screen for a few seconds"}})

on("resource_started", function() net.emit("progress:hello") end)
