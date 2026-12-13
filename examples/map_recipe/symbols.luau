-- Local data only. No drawing and no network traffic.
local records, count = {}, 0
local function within(n, lo, hi)
    return type(n) == "number" and n >= lo and n <= hi
end
local function valid(p)
    return type(p) == "table" and within(p.x,-100000,100000)
        and within(p.y,-100000,100000) and within(p.z,-100000,100000)
end
Symbols = {}
function Symbols.add(target, label, rgb, size, opacity, range, radius)
    local follow = within(target, 1, 4294967295) and target % 1 == 0
    if count >= 64 or not (follow or valid(target))
        or type(label) ~= "string" or #label > 48 or label:find("%c")
        or not within(rgb,0,0xffffff) or rgb % 1 ~= 0
        or not within(size,0.25,4) or not within(opacity,0,1)
        or not within(range,0,100000)
        or not (radius == 0 or within(radius,0.5,100)) then return nil end
    local key = {}
    local r = {label=label, rgb=rgb, size=size, opacity=opacity, range=range, radius=radius}
    if follow then r.player = target
    else r.x, r.y, r.z = target.x, target.y, target.z end
    records[key], count = r, count + 1
    return key
end
function Symbols.read(key, viewer)
    local r = records[key]
    if not r or not valid(viewer) then return nil end
    local p = r
    if r.player then
        local found = player(r.player)
        p = found and found.pos
        if not valid(p) then return nil end
    end
    local d2 = (p.x-viewer.x)^2 + (p.y-viewer.y)^2
    if r.range > 0 and d2 > r.range^2 then return nil end
    return {x=p.x,y=p.y,z=p.z,label=r.label,rgb=r.rgb,size=r.size,
        opacity=r.opacity,range=r.range,radius=r.radius,inside=r.radius > 0 and d2 <= r.radius^2}
end
function Symbols.remove(key)
    if not records[key] then return false end
    records[key], count = nil, count - 1
    return true
end
on("resource_stopping", function() records, count = {}, 0 end)
