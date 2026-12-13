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

local added = nil
local function enter(title: string, items: { Item })
	table.insert(stack, { title = title, items = items, at = 1 })
	draw()
end

-- The lines of a file as categories, in the file's order.
local cars = {}
local function read(file: string, pick: (string, string) -> (), index): { Item }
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
            if index and not index[model] then
                index[model] = {model=model, name=name, category=cat, list=lists[cat], at=#lists[cat]}
            end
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

-- Session-only bookmarks. Selection opens the original stock category
-- at that entry. It never submits a model or repeats a previous command.
local function remember(list, model)
    local old = table.find(list, model)
    if old then table.remove(list, old) end
    table.insert(list, 1, model)
    if #list > 8 then table.remove(list) end
end
local function library(title, index, pins, recent)
    local function inspect(record)
        local pinned = table.find(pins, record.model)
        enter(record.name, {
            {label="Show in " .. record.category, go=function()
                table.insert(stack, {title=record.category, items=record.list, at=record.at})
                draw()
            end},
            {label=if pinned then "Unpin" else "Pin for this session", go=function()
                if pinned then table.remove(pins, pinned) else remember(pins, record.model) end
                -- Return to tools so counts and lists are rebuilt.
                while stack[#stack].title ~= "Local tools" and #stack > 1 do table.remove(stack) end
                draw()
            end},
        })
    end
    local function rows(ids)
        local out = {}
        for _, id in ids do
            local record = index[id]
            if record then
                table.insert(out, {label=record.name, go=function() inspect(record) end})
            end
        end
        return out
    end
    local function narrow(ids, prefix)
        if #ids <= PAGE or #prefix >= 24 then enter(title .. ": " .. prefix, rows(ids)); return end
        local groups, keys, options = {}, {}, {}
        for _, id in ids do
            local key = index[id].name:lower():sub(1, #prefix + 1)
            if not groups[key] then groups[key] = {}; table.insert(keys, key) end
            table.insert(groups[key], id)
        end
        table.sort(keys)
        for _, key in keys do
            table.insert(options, {label=key .. " (" .. #groups[key] .. ")", go=function()
                if key == prefix then enter(title .. ": " .. key, rows(groups[key]))
                else narrow(groups[key], key) end
            end})
        end
        enter(title .. ": " .. prefix, options)
    end
    local all = {}
    for id in index do table.insert(all, id) end
    table.sort(all, function(a,b) return index[a].name:lower() < index[b].name:lower() end)
    local options = {{label="Find by name", go=function() narrow(all, "") end}}
    if #pins > 0 then table.insert(options, {label="Pinned", go=function() enter("Pinned", rows(pins)) end}) end
    if #recent > 0 then table.insert(options, {label="Recent requests", go=function() enter("Recent requests", rows(recent)) end}) end
    enter(title, options)
end

local carPins, carRequests = {}, {}
-- The server's car resource makes it: one each, everyone sees it.
local vehicles = read("vehicles.txt", function(name, model)
    remember(carRequests, model)
	execute("car " .. model)
	ui.notify("Requested " .. name, 3000)
	show(false)
end, cars)

local standard: { Item } = {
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
local looks, lookPins, lookRequests = {}, {}, {}
for _, item in read("peds.txt", function(name, model)
    remember(lookRequests, model)
	skin.set(model)
	ui.notify("Becoming " .. name, 3000)
end, looks) do
	table.insert(standard, item)
end

-- Snapshot of the existing client view; no polling, location transfer,
-- per-peer ping guesses or mutations. Avoid splitting a UTF-8 name.
local function clip(text, limit)
    local cut = utf8.offset(text, limit + 1)
    return if cut then text:sub(1, cut - 1) else text
end
local function roster()
    local session = if type(roster_session) == "function" then roster_session() else {}
    local title = if session.latency then "Players | my ping: " .. session.latency .. " ms" else "Players"
    local people = players()
    table.sort(people, function(a,b) return a.id < b.id end)
    local items = {{label="Refresh snapshot", go=function() table.remove(stack); roster() end}}
    for _, p in people do
        local name = p.name:gsub("%c", " ")
        table.insert(items, {label=clip("#" .. p.id .. " " .. name, COLUMNS - 2)})
    end
    enter(title, items)
end

-- Keep stock F3 actions independent. A receipt adds local tools only;
-- it never authorises an action on another player or vehicle.
local serial, waiting, deadline = 0, nil, 0
local large = false
local extra = nil
-- The page directory is a snapshot. Selection sends only a stable row id
-- back to the VM that published it, never a command from a label.
local epoch, admin = -1, false
local function pageItems(p)
    local entries = {}
    for _, row in ipairs(p.rows) do
        if not row.admin or admin then
            local suffix = (if row.state == nil then "" elseif row.state then " [on]" else " [off]")
                .. (if row.number then " " .. tostring(row.number) else "")
            local label = row.label
            while #label + #suffix > 96 do label = label:sub(1, utf8.offset(label, -1) - 1) end
            table.insert(entries, {label=label .. suffix, go=function()
                show(false)
                if not ui.page(p.owner, p.rev, row.id) then ui.notify("Page changed. Open F3 again.", 2400) end
            end})
        end
    end
    if #entries > PAGE then
        local function find(list, depth)
            if #list <= PAGE or depth > 24 then enter(p.title, list); return end
            local groups, keys, options = {}, {}, {}
            for _, entry in ipairs(list) do
                local s = entry.label:lower()
                local stop = utf8.offset(s, depth + 1)
                local key = if stop then s:sub(1, stop - 1) else s
                if not groups[key] then groups[key] = {}; table.insert(keys, key) end
                table.insert(groups[key], entry)
            end
            table.sort(keys)
            for _, key in ipairs(keys) do
                table.insert(options, {label=key, go=function() find(groups[key], depth+1) end})
            end
            enter(p.title, options)
        end
        local all = table.clone(entries)
        table.insert(entries, 1, {label="Find by name", go=function() find(all, 1) end})
    end
    return entries
end

-- Keep delete out of the changing list. It cannot move under a
-- focused page when a publishing resource stops.
if type(ui.page) == "function" then table.insert(vehicles, standard[2]) end

local function rebuild()
    if type(ui.page) ~= "function" then return end
    epoch = ui.page("epoch")
    local pages = ui.page("list")
    table.sort(pages, function(a,b)
        local x,y = a.title:lower(),b.title:lower()
        if x == y then return a.owner < b.owner end
        return x < y
    end)
    local root = stack[1]
    local items = {standard[1], {label="Characters", go=function()
        local chars = {}
        for i=3,#standard do table.insert(chars, standard[i]) end
        enter("Characters", chars)
    end}}
    local stillHere = false
    for _, p in ipairs(pages) do
        local entries = pageItems(p)
        if #entries > 0 then
            if added == p.rev then stillHere = true end
            table.insert(items, {label=p.title, go=function()
                added = p.rev
                enter(p.title, entries)
            end})
        end
    end

    if extra and not web then table.insert(items, extra) end
    root.items = items
    root.at = math.min(root.at, #items)
    if added and not stillHere and #stack > 1 then stack = {root}; root.at = 1 end
    if #stack == 1 then added = nil end
end

net.on("peds:pages", function(ticket, allow)
    if not open or not waiting or waiting ~= ticket or type(allow) ~= "table" then return end
    waiting = nil
    if now() >= deadline then return end
    local tools = {}
    local function add(key, label, go)
        if allow[key] == true then table.insert(tools, {label=label, go=go}) end
    end
    if next(looks) then add("looks", "Character index", function() library("Characters", looks, lookPins, lookRequests) end) end
    if type(players) == "function" then add("players", "Players in view", roster) end
    if next(cars) then add("cars", "Car index", function() library("Cars", cars, carPins, carRequests) end) end
    add("settings", "SixM settings", function() show(false); execute("settings") end)
    add("controls", "Controls and menu key", function() show(false); execute("rebinds") end)
    if web then
        add("scale", "Toggle larger text", function() large = not large; draw() end)
    end
    if allow.admin == true then
        admin = true
        rebuild()
        if #stack == 1 then draw(); if web and not menu.refresh() then show(false) end end
    end
    if #tools == 0 or not open then return end
    local root = stack[1]
    extra = {label="Local tools", go=function() enter("Local tools", tools) end}
    -- Do not shift an existing row under the pointer or focused button.
    if not web then table.insert(root.items, extra) end
    if #stack == 1 then
        draw()
        if web and not menu.refresh() then show(false) end
    end
end)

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
        if not selected.go then
            table.insert(out, {id="entry-" .. i, label=selected.label, kind="info"})
            continue
        end
        item("entry-" .. i, string.sub(selected.label, 1, 96), function()
            current.at = i
            if selected.go then selected.go() end
            return true
        end)
    end
    if first > 1 then item("prev", "Previous page", function() current.at = first - 1; draw(); return true end) end
    if last < #current.items then item("next", "Next page", function() current.at = last + 1; draw(); return true end) end
    if #stack > 1 then item("back", "Go back", function() table.remove(stack); if #stack == 1 then added = nil end; draw(); return true end) end
    if #stack == 1 and extra then
        item("tools", extra.label, function() extra.go(); return true end)
    end
    if #out == 0 then item("empty", "No entries", function() return false, "No entries are available." end) end
    page.cursor = "entry-" .. current.at
    page.large = large
    page.title = current.title
    page.description = (#current.items > 0 and string.format("%d-%d of %d", first, last, #current.items) or "No entries")
    page.items = out
end

if type(SixMModMenu) == "table" then
    menu = SixMModMenu.new({
        title = "SixM Spawn",
        closeKey = function() return type(input.action_key) == "function" and input.action_key("spawn") or "F3" end,
        pages = { main = page },
        onClose = function() waiting = nil; web = false; open = false; input.capture(false); ui.hide("left") end,
        onBack = function()
            if #stack <= 1 then return false end
            table.remove(stack); if #stack == 1 then added = nil end; draw(); return true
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
			spans = { { 1, clip(s.items[i].label, COLUMNS - 2), "text" } },
		})
	end
	table.insert(rows, { band = "rule", spans = {} })
	table.insert(rows, { band = "plain", spans = { { 1, s.at .. "/" .. #s.items .. "  Enter pick  Bksp back  F3 close", "dim" } } })
	ui.show("left", COLUMNS, rows)
end

function show(on: boolean)
    open = on
    if not on then
        waiting = nil
        if web and menu then menu.close() end
        web = false
        input.capture(false)
        ui.hide("left")
        return
    end
    if on then
        if type(ui.page) == "function" then
            stack = {{title="Spawn", items={}, at=1}}
            admin, extra, added = false, nil, nil
            rebuild()
        elseif #stack == 0 then
            stack = {{title="Spawn", items=table.clone(standard), at=1}}
        elseif extra then
            local root = stack[1]
            if stack[2] and stack[2].title == "Local tools" then stack = {root}; root.at = 1 end
            if root.items[#root.items] == extra then
                table.remove(root.items)
                if root.at > #root.items then root.at = 1 end
            end
            extra = nil
        end
        serial = serial % 999999999 + 1
        local ticket = tostring(serial)
        waiting = ticket
        deadline = now() + 3.5
        net.emit("peds:open", ticket)
        set_timeout(3500, function()
            if waiting == ticket then waiting = nil end
        end)
        if menu and type(IsNuiReady) == "function" and IsNuiReady() then
            browser_rows()
            web = menu.open()
            if web then input.capture(false); ui.hide("left"); return end
            open = true
            waiting = ticket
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
    if web and type(IsNuiFocused) == "function" and not IsNuiFocused() then return show(false) end
    if not web and action("spawn","f3","lb+left") then return show(not open) end
    if not open then return end
    if not web and input.pressed("escape") then return show(false) end
    local changed = false
    if type(ui.page) == "function" then
        if #stack == 1 then added = nil end
        if epoch ~= ui.page("epoch") then
            rebuild()
            if #stack == 1 then draw(); if web and not menu.refresh() then show(false) end end
            changed = true
        end
    end
    if web or not open then return end
	local s = stack[#stack]
	local n = #s.items
	if input.pressed("backspace") or action("back","escape","b") then
		if #stack > 1 then
			table.remove(stack)
			draw()
		else
			show(false)
		end
	elseif not changed and action("accept","enter","a") then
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
	else
		show(not open)
	end
end, { help = "vehicles and peds (F3); /ped reset" })

on("resource_stopping", function() show(false) end)
