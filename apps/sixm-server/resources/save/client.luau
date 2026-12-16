--!strict
-- Puts the player back as the server keeps them: the saved place, then the
-- saved ped (with its look) or their own character's clothes, then says so.
-- From then on it tells the server what they look like whenever that
-- changes. A game too old to
-- be put somewhere (before build 22) is left alone and not saved.

local SETTLE = 4000
-- Passes (2 s each) to have the clothes taken, then to have them all on.
local DRESS_TRIES = 10
local ON_TRIES = 15

local saved: any = nil
local stage = "waiting"
local tries = 0
local sent = ""
-- The stage to go on to once the clothes are on.
local after = "ready"
-- The next look sent says the saved clothes are on again.
local dressed = false

if teleport then
	set_timeout(SETTLE, function()
		net.emit("save:hello")
	end)
end

net.on("save:restore", function(s: any)
	if type(s) ~= "table" then
		stage = "ready"
		return
	end
	saved = s
	if type(s.x) == "number" then
		-- A reconnect can return the exact position the player still occupies.
		-- Do not freeze and rewrite the live entity for that no-op.
		local self = me()
		local current = if self then player(self.id) else nil
		local pos = if current then current.pos else nil
		local at_saved_position = false
		if pos then
			local dx, dy, dz = pos.x - s.x, pos.y - s.y, pos.z - s.z
			at_saved_position = dx * dx + dy * dy + dz * dz <= 0.25 * 0.25
		end
		if not at_saved_position then
			teleport.to(s.x, s.y, s.z)
		end
	end
	stage = "moving"
end)

local function welcome()
	stage = "ready"
	ui.notify("welcome back", 4000)
end

-- A death takes off what a script put on: the server sends the clothes again
-- once the player is back on their feet.
net.on("save:dress", function(outfit: any)
	if type(outfit) == "table" and stage == "ready" then
		saved = { outfit = outfit }
		tries, after, stage = 0, "ready", "dressing"
	end
end)

-- What the player looks like now: a ped and its look's key, or their own
-- character and its clothes.
local function look(): any
	local ped = skin.current()
	local outfit = if ped or not skin.outfit then nil else skin.outfit()
	return { ped = ped or false, preset = (ped and skin.preset and skin.preset()) or false, outfit = outfit or false }
end

set_interval(2000, function()
	if stage == "moving" and not teleport.busy() then
		if saved.ped then
			skin.set(saved.ped, saved.preset)
			-- The ped takes a moment: saving starts after it.
			stage = "changing"
			set_timeout(12000, welcome)
		elseif saved.outfit then
			tries, after, stage = 0, "welcome", "dressing"
		else
			welcome()
		end
	elseif stage == "dressing" then
		-- Refused while the game can't read the clothes yet: tried again.
		local ok, taken = pcall(skin.outfit, saved.outfit)
		tries += 1
		if ok and taken then
			tries, stage = 0, "putting_on"
		elseif tries >= DRESS_TRIES then
			-- Not dressed: the server keeps the clothes it has.
			stage = "done"
		end
	elseif stage == "putting_on" then
		-- They go on a few at a time: what is read before is half a look.
		local on, asked = skin.outfit_done()
		tries += 1
		if asked > 0 and on >= asked then
			dressed = true
			stage = "done"
		elseif tries >= ON_TRIES then
			-- Never release the hold with a half-dressed look.
			stage = "done"
		end
	elseif stage == "done" then
		if after == "welcome" then
			welcome()
		else
			stage = "ready"
		end
	elseif stage == "ready" then
		local now_look = look()
		-- The server takes clothes again from the first look after dressing.
		now_look.dressed = dressed or nil
		dressed = false
		local text = json.encode(now_look)
		if text ~= sent then
			sent = text
			net.emit("save:look", now_look)
		end
	end
end)
