-- Selection closes F3. Reopen for the next step. No text from a name is executed.
local choices, pending = {}, nil
local function show(rows)
	if type(ui.page) == "function" then ui.page({title="Admin", rows=rows}) end
end
local function reset()
	choices, pending = {}, nil
	show({{id="list", label="List players to kick", admin=true}})
end
on("resource_started", reset)
net.on("moderation:list", function(list)
	reset()
	local rows = {{id="list", label="Refresh players", admin=true}}
	for _, p in list do
		local key = "pick" .. p.ticket
		choices[key] = p
		table.insert(rows, {id=key, label="Kick #" .. p.id .. " " .. p.name .. "?", admin=true})
	end
	show(rows)
	ui.notify("Open Admin again to choose a player.")
end)
on("menu_select", function(key)
	if key == "list" then
		reset()
		execute("kick list")
	elseif key == "cancel" then
		reset()
	elseif pending and key == "yes" .. pending.ticket then
		local p = pending
		reset()
		execute("kick confirm #" .. p.id .. " " .. p.ticket)
	elseif choices[key] then
		pending, choices = choices[key], {}
		show({{id="cancel", label="Cancel", admin=true},
			{id="yes" .. pending.ticket, label="Confirm kick #" .. pending.id .. " " .. pending.name, admin=true}})
		ui.notify("Open Admin again to confirm or cancel.")
	end
end)
