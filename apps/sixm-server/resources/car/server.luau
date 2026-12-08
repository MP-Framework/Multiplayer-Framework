--!strict
-- /car [model] makes a shared car in front of the player; /dv removes it.
-- Each player has one at a time: a new one replaces the last.

local WAIT = 3 -- seconds between a player's cars

-- Models by name. Any other is given as its 64-bit hash in hex.
local MODELS: { [string]: string } = {
	tulip = "3d45e1e69ec09232",
}

local cars: { [number]: number } = {} -- player id to their car's object id
local last: { [number]: number } = {}

local function say(to: number, text: string)
	net.emit(to, "chat:add", { kind = "system", text = text })
end

local function take_away(id: number): boolean
	local car = cars[id]
	cars[id] = nil
	return car ~= nil and remove_object(car)
end

register_command("car", function(src, args)
	if src == 0 then
		return print("/car is for players")
	end
	if last[src] and now() - last[src] < WAIT then
		return say(src, "wait a moment before another car")
	end
	local wanted = (args[1] or "tulip"):lower()
	local model = MODELS[wanted] or wanted:match("^0?x?(%x+)$")
	if not model then
		return say(src, "no car called `" .. wanted .. "`: try /car, or a model hash")
	end
	last[src] = now()
	take_away(src)
	local car = spawn_car(src, model)
	if not car then
		return say(src, "no car: move a little first, or that is not a model hash")
	end
	cars[src] = car
	say(src, "your car is in front of you")
end, { help = "a car in front of you: /car [model hash]" })

register_command("dv", function(src)
	say(src, take_away(src) and "your car is gone" or "you have no car from /car")
end, { help = "removes your /car car" })

on("player_left", function(p)
	take_away(p.id)
	last[p.id] = nil
end)

on("resource_stopping", function()
	for id in cars do
		take_away(id)
	end
end)
