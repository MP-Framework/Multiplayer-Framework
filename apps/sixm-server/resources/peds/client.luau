--!strict
-- The spawn menu: vehicles and peds. F3 (or /ped) opens it; Up/Down choose, Enter picks,
-- Backspace goes back, Page Up/Down jump, F3 or Esc closes. /ped reset makes
-- you yourself again.

local COLUMNS = 44
local PAGE = 12

type Item = { label: string, go: (() -> ())? }
type Screen = { title: string, items: { Item }, at: number }

local stack: { Screen } = {} -- the screens open, the last one shown; empty: closed
local open = false

local show: (boolean) -> ()
local draw: () -> ()

local function enter(title: string, items: { Item })
	table.insert(stack, { title = title, items = items, at = 1 })
	draw()
end

-- The lines of a file as categories, in the file's order.
local function read(file: string, pick: (string, string) -> ()): { Item }
	local order: { string } = {}
	local lists: { [string]: { Item } } = {}
	for line in string.gmatch(files.read(file) or "", "[^\r\n]+") do
		local cat, name, model = string.match(line, "^([^#|][^|]*)|([^|]+)|(%x+)$")
		if cat and name and model then
			if not lists[cat] then
				lists[cat] = {}
				table.insert(order, cat)
			end
			table.insert(lists[cat], {
				label = name,
				go = function()
					pick(name, model)
				end,
			})
		end
	end
	local out: { Item } = {}
	for _, cat in order do
		table.insert(out, {
			label = cat .. " (" .. #lists[cat] .. ")",
			go = function()
				enter(cat, lists[cat])
			end,
		})
	end
	return out
end

-- The server's car resource makes it: one each, everyone sees it.
local vehicles = read("vehicles.txt", function(name, model)
	execute("car " .. model)
	ui.notify("Spawning " .. name, 3000)
	show(false)
end)

local top: { Item } = {
	{
		label = "Vehicles",
		go = function()
			enter("Vehicles", vehicles)
		end,
	},
	{
		label = "Remove my vehicle",
		go = function()
			execute("dv")
			show(false)
		end,
	},
	{
		label = "Be yourself again",
		go = function()
			skin.reset()
			show(false)
		end,
	},
}
for _, item in read("peds.txt", function(name, model)
	skin.set(model)
	ui.notify("Becoming " .. name, 3000)
end) do
	table.insert(top, item)
end

function draw()
	local s = stack[#stack]
	local rows: { any } = { { band = "title", spans = { { 1, s.title, "heading" } } } }
	local first = math.floor((s.at - 1) / PAGE) * PAGE + 1
	for i = first, math.min(first + PAGE - 1, #s.items) do
		table.insert(rows, {
			band = if i == s.at then "selected" else "plain",
			spans = { { 1, string.sub(s.items[i].label, 1, COLUMNS - 2), "text" } },
		})
	end
	table.insert(rows, { band = "rule", spans = {} })
	table.insert(rows, { band = "plain", spans = { { 1, s.at .. "/" .. #s.items .. "  Enter pick  Bksp back  F3 close", "dim" } } })
	ui.show("left", COLUMNS, rows)
end

function show(on: boolean)
	open = on
	input.capture(on)
	if on then
		-- Where it was left, else the top.
		if #stack == 0 then
			table.insert(stack, { title = "Spawn", items = top, at = 1 })
		end
		draw()
	else
		ui.hide("left")
	end
end

local function move(to: number)
	local s = stack[#stack]
	s.at = math.clamp(to, 1, #s.items)
	draw()
end

on("tick", function()
	if input.pressed("f3") then
		return show(not open)
	end
	if not open then
		return
	end
	local s = stack[#stack]
	local n = #s.items
	if input.pressed("escape") then
		show(false)
	elseif input.pressed("backspace") then
		if #stack > 1 then
			table.remove(stack)
			draw()
		else
			show(false)
		end
	elseif input.pressed("enter") then
		local go = s.items[s.at].go
		if go then
			go()
		end
	elseif input.pressed("up") then
		move((s.at - 2) % n + 1)
	elseif input.pressed("down") then
		move(s.at % n + 1)
	elseif input.pressed("pageup") then
		move(s.at - PAGE)
	elseif input.pressed("pagedown") then
		move(s.at + PAGE)
	end
end)

register_command("ped", function(_, args)
	if args[1] == "reset" then
		skin.reset()
	else
		show(not open)
	end
end, { help = "vehicles and peds (F3); /ped reset" })
