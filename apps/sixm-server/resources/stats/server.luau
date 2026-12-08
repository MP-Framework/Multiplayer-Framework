-- One line per player seen, every 10 s from each game (see mods/sixm stats.rs).
net.on("sixm:stats", function(src: number, line: any)
	if type(line) == "string" and #line < 400 and string.match(line, "^[%w_=%. %-]+$") then
		print("STATS from=" .. src .. " " .. line)
	end
end)
