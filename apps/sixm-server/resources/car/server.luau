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
	local model = MODELS[wanted] or wanted:gsub("^0x", "")
	if #model == 0 or #model > 16 or not model:match("^%x+$") or model:match("^0+$") then
		return say(src, "Unknown vehicle. Use F3, /car tulip, or /car with a valid model hash.")
	end
	last[src] = now()
	local car = spawn_car(src, model)
	if not car then
		print("spawn rejected player=" .. src .. " model=" .. model)
		return say(src, "Server could not register your car. Move a little, or remove an old car with /dv and try again.")
	end
	take_away(src)
	cars[src] = car
	say(src, "Car #" .. car .. " registered. Waiting for the game to create it.")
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
