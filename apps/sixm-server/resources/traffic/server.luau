-- Asked for when a game says its mode, which it does on connecting.
net.on("sixm:mode", function(src: number)
	net.emit(src, "sixm:traffic", true)
end)
