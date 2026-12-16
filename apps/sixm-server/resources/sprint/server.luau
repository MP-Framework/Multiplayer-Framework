-- Quick races anyone can start: from where the organizer stands to the
-- marker on their map. Players near the organizer join; after a countdown
-- the first the server sees at the finish wins, and is paid through the
-- jobs resource's wallet when it runs.
--
-- /sprint          start one to your map marker (players near you are asked)
-- /sprint join     join the one asked of you
-- /sprint leave    leave it

local NEAR = 150              -- m from the organizer to be asked
local JOIN_FOR = 30           -- s to join
local COUNT = 5               -- s countdown
local REACH = 25              -- m from the finish that counts
local MIN_TRIP, MAX_TRIP = 400, 8000
local FASTEST = 75            -- m/s: a finish faster than this doesn't count
local LIMIT = 600             -- s a sprint may run
local PRIZE, PER_RACER = 150, 75
local EVERY = 60              -- s between a player's sprints

local sprint = nil            -- {by, start, finish, racers = {id=true}, state, at}
local last = {}

local function say(id, text) net.emit(id, "chat:add", {kind="system", text=text}) end
local function d2(a, b) local dx, dy = a.x - b.x, a.y - b.y return math.sqrt(dx * dx + dy * dy) end
local function each(fn) if sprint then for id in sprint.racers do fn(id) end end end

local function finish(text)
	each(function(id) if player(id) then net.emit(id, "sprint:end") ; if text then say(id, text) end end end)
	sprint = nil
end

net.on("sprint:open", function(src, x, y, z)
	if type(x) ~= "number" or type(y) ~= "number" or math.abs(x) > 100000 or math.abs(y) > 100000 then
		return say(src, "Put a marker on your map first (the race's finish).")
	end
	if sprint then return say(src, "A sprint is on: wait for it to end.") end
	if last[src] and now() - last[src] < EVERY then return say(src, "You can start another sprint in " .. math.ceil(EVERY - (now() - last[src])) .. " s.") end
	local p = player(src)
	if not p or not p.pos or p.zone ~= 0 then return say(src, "Be in the world to start a sprint.") end
	local finish_at = {x=x, y=y, z=z or 0}
	local trip = d2(p.pos, finish_at)
	if trip < MIN_TRIP or trip > MAX_TRIP then
		return say(src, string.format("Put the finish %d m to %d km away (it's %.1f km).", MIN_TRIP, MAX_TRIP // 1000, trip / 1000))
	end
	last[src] = now()
	sprint = {by=src, start=p.pos, finish=finish_at, trip=trip, racers={[src]=true}, state="lobby", at=now() + JOIN_FOR}
	net.emit(src, "sprint:finish", finish_at)
	say(src, string.format("Sprint to your marker, %.1f km. Players near you have %d s to /sprint join.", trip / 1000, JOIN_FOR))
	for _, o in players() do
		if o.id ~= src and o.pos and o.zone == 0 and d2(o.pos, p.pos) <= NEAR then
			say(o.id, string.format("%s starts a sprint (%.1f km): /sprint join in the next %d s.", p.name, trip / 1000, JOIN_FOR))
		end
	end
end)

local function step()
	local t = now()
	if sprint then
		local s = sprint
		if s.state == "lobby" and t >= s.at then
			local n = 0 for _ in s.racers do n += 1 end
			s.state, s.at, s.count = "count", t + COUNT, n
			each(function(id) net.emit(id, "sprint:go", COUNT) end)
		elseif s.state == "count" and t >= s.at then
			s.state, s.began = "running", t
			each(function(id) say(id, "Go!") end)
		elseif s.state == "running" then
			if t - s.began > LIMIT then return finish("Nobody finished in time: the sprint is off."), set_timeout(500, step) end
			for id in s.racers do
				local p = player(id)
				if not p then
					s.racers[id] = nil
				elseif p.pos and d2(p.pos, s.finish) <= REACH then
					if t - s.began < s.trip / FASTEST then
						s.racers[id] = nil
						net.emit(id, "sprint:end")
						say(id, "That was faster than any car: you're out of this sprint.")
					else
						local prize = PRIZE + PER_RACER * math.max(0, s.count - 1)
						local text = string.format("%s won the sprint in %d s!", p.name, math.floor(t - s.began))
						pcall(call, "jobs", "pay", id, prize, "for winning a sprint")
						pcall(call, "progress", "did", id, "sprint_win")
						return finish(text), set_timeout(500, step)
					end
				end
			end
			if next(s.racers) == nil then sprint = nil end
		end
	end
	set_timeout(500, step)
end
set_timeout(500, step)

register_command("sprint", function(src, args)
	if src <= 0 then return print("/sprint is for players.") end
	local verb = args[1] and string.lower(args[1])
	if verb == nil then return net.emit(src, "sprint:ask") end
	if verb == "join" then
		local p = player(src)
		if not sprint or sprint.state ~= "lobby" then return say(src, "No sprint is taking racers.") end
		if sprint.racers[src] then return say(src, "You're in.") end
		if not p or not p.pos or d2(p.pos, sprint.start) > NEAR then return say(src, "Get near the start to join.") end
		sprint.racers[src] = true
		net.emit(src, "sprint:finish", sprint.finish)
		return each(function(id) say(id, p.name .. " joined the sprint.") end)
	end
	if verb == "leave" then
		if not sprint or not sprint.racers[src] then return say(src, "You're in no sprint.") end
		sprint.racers[src] = nil
		net.emit(src, "sprint:end")
		if next(sprint.racers) == nil then sprint = nil end
		return say(src, "You left the sprint.")
	end
	say(src, "Usage: /sprint [join | leave]")
end, {help="Quick races to your map marker: /sprint, /sprint join", usage="/sprint [join | leave]",
	details={"no value: a race from here to your map marker (0.4-8 km); players near you are asked",
		"join: the sprint you were asked to, near its start", "leave: drop out"}, complete={{"join", "leave"}}})

on("player_left", function(p) if sprint then sprint.racers[p.id] = nil end last[p.id] = nil end)
