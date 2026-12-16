-- Settings for MP Framework Online.

PROGRESS = {
	-- XP for each thing a player does. Other resources report them; a name
	-- missing here earns nothing.
	xp = {
		taxi = 100,          -- a taxi fare delivered (jobs)
		delivery = 100,      -- a delivery made (jobs)
		race_finish = 50,    -- finishing a race with someone else in it (race)
		race_win = 200,      -- winning one, on top of finishing (race)
		sprint_win = 150,    -- winning a /sprint (sprint)
		turf_take = 250,     -- your crew takes a turf while you're in it (crews)
		bounty = 200,        -- claiming a bounty (events), plus bounty.kill_xp a kill
		bounty_survived = 300, -- surviving one to the end (events), plus bounty.kill_xp a kill
		online = 10,         -- every 10 minutes in the game
	},

	-- XP from level L to L+1: level_base + level_step * (L - 1). Max level.
	level_base = 500,
	level_step = 250,
	max_level = 100,
	-- Wallet money for reaching level L: level_cash * L.
	level_cash = 100,

	-- Daily tasks: three from this list each day (UTC), the same for
	-- everyone. `count` times `what` (an XP name above).
	daily = {
		{what="taxi", count=3, text="Deliver %d taxi fares"},
		{what="delivery", count=3, text="Make %d deliveries"},
		{what="race_finish", count=2, text="Finish %d races"},
		{what="race_win", count=1, text="Win a race"},
		{what="sprint_win", count=1, text="Win a sprint"},
		{what="turf_take", count=1, text="Take a turf with your crew"},
		{what="bounty", count=1, text="Claim a bounty"},
		{what="online", count=6, text="Play for an hour (%d x 10 min)"},
	},
	-- Bounties: money for claiming one and for surviving one, and how much
	-- more money and XP each of the target's kills adds (counted up to max_kills).
	bounty = {cash = 250, survive_cash = 500, kill_cash = 50, kill_xp = 50, max_kills = 10},
	daily_xp = 500,          -- for each task done
	daily_cash = 1000,
	-- All three done: this much more, plus streak_step for each day in a row
	-- before it (up to streak_max days).
	all_xp = 1000,
	all_cash = 2500,
	streak_step = 250,
	streak_max = 7,
}

-- Approximate, unverified XY adapted from GTA VI Landmarks Data (CC BY 4.0),
-- gtadb.org and contributors, https://map.gtadb.org
-- https://creativecommons.org/licenses/by/4.0/ . Z=0 is for map pins only.
DEALER = {
    buy_anywhere=false, dealer_radius=60,
    locations={
        {name="Ubermacht Dealership",x=-1606.4,y=-1873.5,z=0},
        {name="Marlin Motors",x=-1631.7,y=-1750.6,z=0},
        {name="Vapid Dealership",x=-1987.5,y=-2339.1,z=0},
        {name="Status Auto Imports",x=-561.9,y=1467.3,z=0},
        {name="VCA Motorsports",x=-1237.9,y=601.9,z=0},
        {name="Fontana Motorsports",x=-6320.0,y=275.8,z=0},
    },
}
