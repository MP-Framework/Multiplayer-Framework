-- Map layers share a resource now. Rebuild the union on either update.
local dealers, stop = {}, nil
local function refresh()
    if type(map) ~= "table" or type(map.marks) ~= "function" then return end
    local marks = {}
    if stop then table.insert(marks, {x=stop.x,y=stop.y,z=stop.z,kind="place",label=string.sub(stop.label,1,32)}) end
    for _, d in dealers do
        table.insert(marks, {x=d.x,y=d.y,z=d.z,kind="place",label=string.sub("Cars: " .. d.name,1,32),icon="blip_car"})
    end
    map.marks(if #marks > 0 then marks else nil)
end
net.on("garage:dealers", function(list) dealers = list or {}; refresh() end)
net.on("jobs:mark", function(m) stop = m; refresh() end)
on("resource_started", function() net.emit("online:hello") end)

local shown = false
local function dollars(n: number): string
	local s = tostring(math.floor(math.abs(n))):reverse():gsub("(%d%d%d)", "%1,"):reverse():gsub("^,", "")
	return (if n < 0 then "-$" else "$") .. s
end

local function notice(kind: string, title: string, line: string?, ms: number)
	if not (ui.game_notice and ui.game_notice(kind, title, line, ms / 1000)) then
		ui.notify(if line then title .. " (" .. line .. ")" else title, ms)
	end
end

net.on("online:notice", function(w: any)
	if type(w) ~= "table" or type(w.cash) ~= "number" or type(w.rank) ~= "number" then
		return
	end
	if w.ranked then
		notice("big", "RANK UP", "Rank " .. w.rank, 6000)
	end
	if type(w.gained) == "number" or type(w.rp) == "number" then
		local parts = {}
		if type(w.gained) == "number" then
			table.insert(parts, (if w.gained >= 0 then "+" else "") .. dollars(w.gained))
		end
		if type(w.rp) == "number" then
			table.insert(parts, "+" .. w.rp .. " RP")
		end
		notice("toast", table.concat(parts, "  "), if type(w.why) == "string" then w.why else nil, 5000)
	elseif not shown then
		shown = true
		ui.notify(string.format("%s, rank %d", dollars(w.cash), w.rank), 5000)
	end
end)
