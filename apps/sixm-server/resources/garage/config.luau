-- Settings for the garage. Edit this file on your server: a copy you have
-- changed is kept when the server updates its bundled resources (the new
-- version goes to resources/.new to compare).

GARAGE = {
	-- true: /buy works anywhere. false: only within `dealer_radius` metres of
	-- a dealer (marked on everyone's map).
	buy_anywhere = false,
	dealer_radius = 60,

	-- The dealers. Admins can add and remove more in the game (/dealer add,
	-- /dealer remove); /dealer reset goes back to this list.
	-- These are the game's own car dealerships. Positions from "GTA VI
	-- Landmarks Data" (CC BY 4.0) by gtadb.org and contributors,
	-- https://map.gtadb.org: community-placed, approximate until checked in
	-- the game. z 0: on the map only.
	dealers = {
		{name="Ubermacht Dealership", x=-1606.4, y=-1873.5, z=0},
		{name="Marlin Motors", x=-1631.7, y=-1750.6, z=0},
		{name="Vapid Dealership", x=-1987.5, y=-2339.1, z=0},
		{name="Status Auto Imports", x=-561.9, y=1467.3, z=0},
		{name="VCA Motorsports", x=-1237.9, y=601.9, z=0},
		{name="Fontana Motorsports", x=-6320.0, y=275.8, z=0},
	},
}
