--!strict
-- The ped menu. F7 (or /ped) opens it; Up/Down choose, Enter picks,
-- Backspace goes back, Page Up/Down jump, F7 or Esc closes. /ped reset makes
-- you yourself again.

local COLUMNS = 44
local PAGE = 12

type Ped = { name: string, model: string }

local categories: { string } = {}
local peds: { [string]: { Ped } } = {}

for line in string.gmatch(files.read("peds.txt") or "", "[^\r\n]+") do
	local cat, name, model = string.match(line, "^([^#|][^|]*)|([^|]+)|(%x+)$")
	if cat and name and model then
		if not peds[cat] then
			peds[cat] = {}
			table.insert(categories, cat)
		end
		table.insert(peds[cat], { name = name, model = model })
	end
end

local open = false
local inside: string? = nil -- the category shown, nil at the top
local at = 1
local top_at = 1 -- where the top list was

local function entries(): { string }
	local out = {}
	if inside then
		for _, p in peds[inside] do
			table.insert(out, p.name)
		end
	else
		table.insert(out, "Be yourself again")
		for _, c in categories do
			table.insert(out, c .. " (" .. #peds[c] .. ")")
		end
	end
	return out
end

local function draw()
	local list = entries()
	local rows: { any } = { { band = "title", spans = { { 1, inside or "Peds", "heading" } } } }
	local first = math.floor((at - 1) / PAGE) * PAGE + 1
	for i = first, math.min(first + PAGE - 1, #list) do
		table.insert(rows, {
			band = if i == at then "selected" else "plain",
			spans = { { 1, string.sub(list[i], 1, COLUMNS - 2), "text" } },
		})
	end
	table.insert(rows, { band = "rule", spans = {} })
	table.insert(rows, { band = "plain", spans = { { 1, at .. "/" .. #list .. "  Enter pick  Bksp back  F7 close", "dim" } } })
	ui.show("left", COLUMNS, rows)
end

local function show(on: boolean)
	open = on
	input.capture(on)
	if on then
		draw()
	else
		ui.hide("left")
	end
end

local function pick()
	if inside then
		local p = peds[inside][at]
		skin.set(p.model)
		ui.notify("Becoming " .. p.name, 3000)
	elseif at == 1 then
		skin.reset()
		show(false)
	else
		top_at = at
		inside = categories[at - 1]
		at = 1
		draw()
	end
end

on("tick", function()
	if input.pressed("f7") then
		return show(not open)
	end
	if not open then
		return
	end
	local n = #entries()
	if input.pressed("escape") then
		show(false)
	elseif input.pressed("backspace") then
		if inside then
			inside = nil
			at = top_at
			draw()
		else
			show(false)
		end
	elseif input.pressed("enter") then
		pick()
	elseif input.pressed("up") then
		at = (at - 2) % n + 1
		draw()
	elseif input.pressed("down") then
		at = at % n + 1
		draw()
	elseif input.pressed("pageup") then
		at = math.max(1, at - PAGE)
		draw()
	elseif input.pressed("pagedown") then
		at = math.min(n, at + PAGE)
		draw()
	end
end)

register_command("ped", function(_, args)
	if args[1] == "reset" then
		skin.reset()
	else
		show(not open)
	end
end, { help = "the ped menu (F7); /ped reset" })
