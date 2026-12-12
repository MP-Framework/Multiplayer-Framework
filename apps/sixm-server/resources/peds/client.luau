local function action(id: string, key: string, pad: string?): boolean
    if type(input.action_pressed) == "function" then return input.action_pressed(id) end
    return input.pressed(key) or (pad ~= nil and type(input.pad_pressed) == "function" and input.pad_pressed(pad))
end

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
local web = false
local menu = nil
local page = { title = "Spawn", items = {{id="empty",label="No entries",kind="button",disabled=true,onSelect=function() end}} }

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
	ui.notify("Requested " .. name, 3000)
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

local function browser_rows()
    local current = stack[#stack]
    local first = math.floor((current.at - 1) / PAGE) * PAGE + 1
    local last = math.min(first + PAGE - 1, #current.items)
    local out = {}
    local function item(id, label, run, detail)
        table.insert(out, { id=id, label=label, kind="button", onSelect=run, detail=detail })
    end
    for i = first, last do
        local selected = current.items[i]
        item("entry-" .. i, string.sub(selected.label, 1, 96), function()
            current.at = i
            if selected.go then selected.go() end
            return true
        end)
    end
    if first > 1 then item("prev", "Previous page", function() current.at = first - 1; draw(); return true end) end
    if last < #current.items then item("next", "Next page", function() current.at = last + 1; draw(); return true end) end
    if #stack > 1 then item("back", "Go back", function() table.remove(stack); draw(); return true end) end
    if #out == 0 then item("empty", "No entries", function() return false, "No entries are available." end) end
    page.title = current.title
    page.description = (#current.items > 0 and string.format("%d-%d of %d", first, last, #current.items) or "No entries")
    page.items = out
end

if type(SixMModMenu) == "table" then
    menu = SixMModMenu.new({
        title = "SixM Spawn",
        closeKey = function() return type(input.action_key) == "function" and input.action_key("spawn") or "F3" end,
        pages = { main = page },
        onClose = function() web = false; open = false; input.capture(false); ui.hide("left") end,
        onBack = function()
            if #stack <= 1 then return false end
            table.remove(stack); draw(); return true
        end,
    })
end

function draw()
    if web and menu then
        browser_rows()
        return
    end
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
    if not on then
        if web and menu then menu.close() end
        web = false
        input.capture(false)
        ui.hide("left")
        return
    end
    if on then
		-- Where it was left, else the top.
		if #stack == 0 then
			table.insert(stack, { title = "Spawn", items = top, at = 1 })
		end
        if menu and type(IsNuiReady) == "function" and IsNuiReady() then
            browser_rows()
            web = menu.open()
            if web then input.capture(false); ui.hide("left"); return end
            open = true
        end
        input.capture(true)
        draw()
    end
end

local function move(to: number)
	local s = stack[#stack]
	s.at = math.clamp(to, 1, #s.items)
	draw()
end

on("tick", function()
    if web then
        if type(IsNuiFocused) == "function" and not IsNuiFocused() then show(false) end
        return
    end
	if action("spawn","f3","lb+left") then
		return show(not open)
	end
	if not open then
		return
	end
	local s = stack[#stack]
	local n = #s.items
	if input.pressed("escape") then
		show(false)
	elseif input.pressed("backspace") or action("back","escape","b") then
		if #stack > 1 then
			table.remove(stack)
			draw()
		else
			show(false)
		end
	elseif action("accept","enter","a") then
		local go = s.items[s.at].go
		if go then
			go()
		end
	elseif action("up","up","up") then
		move((s.at - 2) % n + 1)
	elseif action("down","down","down") then
		move(s.at % n + 1)
	elseif action("page_up","pageup") then
		move(s.at - PAGE)
	elseif action("page_down","pagedown") then
		move(s.at + PAGE)
	end
end)

register_command("ped", function(_, args)
	if args[1] == "reset" then
		skin.reset()
	elseif args[1] == "open" then
		-- Opened from elsewhere (the chat box's F3): open, never closed.
		if not open then show(true) end
	else
		show(not open)
	end
end, { help = "vehicles and peds (F3); /ped reset" })

on("resource_stopping", function() show(false) end)
