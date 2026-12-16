-- Dealer purchases, sales and saved looks commit with the wallet.
-- /dealer [category]     prices, or the cars in a category
-- /buy <name>            buys a car (at a dealer, if the server has any)
-- /garage                your cars; /garage <name> brings one out
-- /garage save           keeps the looks of the garage car you sit in
-- /sell <name>           sells a car back for half
-- admins: /dealer add <name> (where you stand) | remove <name> | list | reset

local SELL_BACK = 0.5
local OUT_EVERY = 30          -- s between garage cars
local AT_DEALER = DEALER.dealer_radius          -- m from a dealer that counts as there
local MAX_OWNED = 10
local MAX_DEALERS = 10

-- What a category is typed as.
local KEYS = {["Motorcycles & Bicycles"]="bikes", ["Coupes & Sedans"]="coupes", ["Vans & Buses"]="vans",
	["SUVs & Pickups"]="suvs", ["Off-Road"]="offroad", ["Muscle"]="muscle", ["Sports Classics"]="classics",
	["Sports"]="sports", ["Super"]="super"}
local by_name = {}
local categories = {}
for _, c in CARS do
	by_name[string.lower(c.name)] = c
	if not categories[c.cat] then categories[c.cat] = c.price end
end
-- A name as typed: every word after the command, in lower case.
local function typed(args, from) return args[from] and string.lower(table.concat(args, " ", from)) end
local function valid(list)
    if type(list) ~= "table" or #list > MAX_DEALERS then return false end
    local count=0
    for i,d in list do
        if type(i)~="number" or i%1~=0 or i<1 or i>#list or type(d)~="table"
            or type(d.name)~="string" or #d.name<1 or #d.name>32 then return false end
        for _,axis in {"x","y","z"} do
            if type(d[axis])~="number" or not (math.abs(d[axis])<math.huge) then return false end
        end
        count+=1
    end
    return count==#list
end
local saved=store.get("dealers")
local dealers=if valid(saved) then saved else table.clone(DEALER.locations)
local out = {}                -- id -> {obj, name}
local last_out = {}           -- id -> time

local function say(id, text) net.emit(id, "chat:add", {kind="system", text=text}) end
local function find(list, name) for i, c in list do if c.name == name then return i, c end end end

local function at_dealer(id)
	if DEALER.buy_anywhere or #dealers == 0 then return true end
	local p = player(id)
	if not p or not p.pos then return false end
	for _, d in dealers do
		local dx, dy = p.pos.x - d.x, p.pos.y - d.y
		if dx * dx + dy * dy <= AT_DEALER * AT_DEALER then return true end
	end
	return false
end

local function put_away(id)
	local o = out[id]
	if o then remove_object(o.obj) end
	out[id] = nil
end

register_command("dealer", function(src, args)
	local tell = function(text) if src > 0 then say(src, text) else print(text) end end
	local verb = args[1] and string.lower(args[1])
	if verb == "add" or verb == "remove" or verb == "list" or verb == "reset" then
		if src > 0 and not is_admin(src) then return tell("Admin access required.") end
		local name = args[2] and table.concat(args, " ", 2)
		if verb == "reset" then
            store.set("dealers",nil)
            dealers=table.clone(DEALER.locations)
            net.emit(-1,"garage:dealers",dealers)
            return tell("Configured dealers restored.")
        end
        if verb == "list" then
            tell("buy_anywhere: "..tostring(DEALER.buy_anywhere))
			if #dealers == 0 then return tell("No dealers: cars can be bought anywhere.") end
			for _, d in dealers do tell(string.format("%s: %.0f, %.0f", d.name, d.x, d.y)) end
			return
		end
		if verb == "add" then
			if src <= 0 then return tell("Add a dealer from the game: it goes where you stand.") end
			local p = player(src)
			if not name or #name == 0 or #name > 32 then return tell("Usage: /dealer add <name>") end
			if not p or not p.pos then return tell("Your position isn't known yet.") end
			if #dealers >= MAX_DEALERS then return tell("At most " .. MAX_DEALERS .. " dealers.") end
			table.insert(dealers, {name=name, x=p.pos.x, y=p.pos.y, z=p.pos.z})
			store.set("dealers", dealers)
			net.emit(-1, "garage:dealers", dealers)
			return tell("Dealer " .. name .. " is where you stand. Cars are now bought at dealers only.")
		end
		local i = find(dealers, name)
		if not i then return tell("No dealer called " .. tostring(name) .. ".") end
		table.remove(dealers, i)
		store.set("dealers", dealers)
		net.emit(-1, "garage:dealers", dealers)
		return tell("Removed the dealer " .. name .. ".")
	end
	if verb == nil then
		local list = {}
		for cat, price in categories do table.insert(list, {cat, price}) end
		table.sort(list, function(a, b) return a[2] < b[2] end)
		for _, c in list do tell(string.format("%s from $%d: /dealer %s", c[1], c[2], KEYS[c[1]] or c[1])) end
		return tell("Then /buy <name>. Earn money with /job taxi or /job delivery.")
	end
	local shown = 0
	for _, c in CARS do
		if KEYS[c.cat] == verb and shown < 30 then
			tell(string.format("%s: $%d", c.name, c.price))
			shown += 1
		end
	end
	if shown == 0 then tell("No such category: /dealer lists them.") end
end, {help="The car dealer: /dealer [category]", usage="/dealer [category]",
	details={"no value: the categories and their prices", "a category (bikes, coupes, vans, suvs, offroad, muscle, classics, sports, super): its cars", "admins: add <name>, remove <name>, list, reset"}})

register_command("buy", function(src, args)
	if src <= 0 then return print("/buy is for players.") end
	local name = typed(args, 1)
	local car = name and by_name[name]
	if not car then return say(src, "Usage: /buy <name>. /dealer shows the cars.") end
	if not at_dealer(src) then return say(src, "Go to a car dealer (on your map) to buy.") end
	local list = Online.cars(src)
	if not list then return say(src, "Garage unavailable.") end
	if find(list, car.name) then return say(src, "You already own a " .. car.name .. ": /garage " .. car.name) end
	if #list >= MAX_OWNED then return say(src, "Your garage is full (" .. MAX_OWNED .. " cars): /sell one first.") end
	table.insert(list, {name=car.name, model=car.model, paid=car.price})
    if not Online.trade(src, list, -car.price, "Bought " .. car.name, function()
        say(src, "The " .. car.name .. " is yours: /garage " .. car.name .. " brings it out.")
    end) then say(src, "Unable to buy: check your balance (/money).") end
end, {help="Buy a car: /buy <name>", usage="/buy <name>", details={"name: a car from /dealer, paid from your wallet"}})

register_command("sell", function(src, args)
	if src <= 0 then return print("/sell is for players.") end
	local name = typed(args, 1)
	local list = Online.cars(src)
	if not list then return say(src, "Garage unavailable.") end
	local i, car = find(list, by_name[name or ""] and by_name[name].name or name)
	if not i then return say(src, "You don't own a " .. tostring(name) .. ".") end
	table.remove(list, i)
    if not Online.trade(src, list, math.floor(car.paid * SELL_BACK), "Sold " .. car.name, function()
        if out[src] and out[src].name == car.name then put_away(src) end
    end) then say(src, "Unable to sell.") end
end, {help="Sell one of your cars for half: /sell <name>", usage="/sell <name>", details={"name: one of your cars; half its price goes to your wallet"}})

register_command("garage", function(src, args)
	if src <= 0 then return print("/garage is for players.") end
	local list = Online.cars(src)
	if not list then return say(src, "Garage unavailable.") end
	local verb = args[1] and string.lower(args[1])
	if verb == nil then
		if #list == 0 then return say(src, "Your garage is empty: /dealer, then /buy.") end
		local names = {}
		for _, c in list do table.insert(names, c.name) end
		return say(src, "Your cars: " .. table.concat(names, ", ") .. ". /garage <name> brings one out.")
	end
	if verb == "save" then
		local o, p = out[src], player(src)
		if not o or not p or not p.car or not p.car.driver or p.car.object ~= o.obj then
			return say(src, "Sit in the car you brought out of your garage, then /garage save.")
		end
		local looks = car_looks(o.obj)
		if not looks then return say(src, "Its looks aren't known yet: try again in a moment.") end
		local i, car = find(list, o.name)
		if not i then return end
		if car_model(o.obj) ~= car.model then return say(src, "Different car model.") end
        car.looks = looks
        if not Online.trade(src, list, 0, nil, function() say(src, "Saved: " .. o.name) end) then
            say(src, "Unable to save.")
        end
        return
	end
	local want = typed(args, 1)
	local _, car = find(list, by_name[want] and by_name[want].name or want)
	if not car then return say(src, "You don't own a " .. want .. ".") end
	if last_out[src] and now() - last_out[src] < OUT_EVERY then
		return say(src, string.format("Your next car in %d s.", math.ceil(OUT_EVERY - (now() - last_out[src]))))
	end
	put_away(src)
	local obj = spawn_car(src, car.model, {handoff=true})
	if not obj then return say(src, "The car couldn't be made here: move a little and try again.") end
	last_out[src] = now()
	out[src] = {obj=obj, name=car.name}
	say(src, "Your " .. car.name .. " is in front of you.")
	if car.looks then
		local tries = 0
		local function dress()
			tries += 1
			if not out[src] or out[src].obj ~= obj then return end
			if car_looks(obj) and set_car_looks(obj, car.looks) then return end
			if tries < 10 then set_timeout(1000, dress) end
		end
		set_timeout(1500, dress)
	end
end, {help="Your cars: /garage [name | save]", usage="/garage [name | save]",
	details={"no value: the cars you own", "a name: brings that car out (one at a time)", "save: keeps the looks of the garage car you sit in"}})

on("player_left", function(p) put_away(p.id); last_out[p.id] = nil end)
on("player_joined", function(p) net.emit(p.id, "garage:dealers", dealers) end)
net.on("online:hello", function(src) net.emit(src, "garage:dealers", dealers) end)
