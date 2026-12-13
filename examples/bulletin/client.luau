net.on("bulletin:show", function(text, title, kind, left)
    if type(ui.card) == "function" then
        ui.card(text, title, kind, left)
    end
end)
on("resource_started", function() net.emit("bulletin:ready") end)
