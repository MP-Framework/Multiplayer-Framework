--!strict
local CAR = "3d45e1e69ec09232" -- a tulip

local cars: { [number]: number } = {} -- player id to their car

local function say(to: number, text: string)
	net.emit(to, "chat:add", { kind = "system", text = "Meetup: " .. text })
end

register_command("setmeet", function(source)
	local p = player(source)
	if not p or not p.pos then
		return print("setmeet: join the game first")
	end
	store.set("meet", p.pos)
	say(-1, "The meet has moved. Type /meet to go there.")
end, { help = "moves the meet to where you stand", restricted = true })

register_command("meet", function(source)
	local at = store.get("meet")
	if not at then
		return say(source, "No meet is set yet.")
	end
	net.emit(source, "meetup:go", at)
end, { help = "go to the meet" })

register_command("meetcar", function(source)
	-- A new car replaces the player's last one.
	if cars[source] then
		remove_object(cars[source])
	end
	cars[source] = spawn_car(source, CAR)
end, { help = "a car for the meet" })

on("player_left", function(p)
	if cars[p.id] then
		remove_object(cars[p.id])
		cars[p.id] = nil
	end
end)
