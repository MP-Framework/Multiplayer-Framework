-- Settings for progress (XP, levels, daily tasks). Edit this file on your
-- server: a copy you have changed is kept when the server updates its
-- bundled resources (the new version goes to resources/.new to compare).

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
		bounty = 200,        -- claiming a bounty (events)
		online = 10,         -- every 10 minutes in the game
	},

	-- XP from level L to L+1: level_base + level_step * (L - 1). Max level.
	level_base = 500,
	level_step = 250,
	max_level = 100,
	-- Wallet money for reaching level L: level_cash * L (needs jobs).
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
	daily_xp = 500,          -- for each task done
	daily_cash = 1000,
	-- All three done: this much more, plus streak_step for each day in a row
	-- before it (up to streak_max days).
	all_xp = 1000,
	all_cash = 2500,
	streak_step = 250,
	streak_max = 7,
}
