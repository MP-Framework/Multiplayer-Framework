--!strict
net.on("meetup:go", function(at)
	teleport.to(at.x, at.y, at.z)
	ui.notify("Welcome to the meet", 3000)
end)
