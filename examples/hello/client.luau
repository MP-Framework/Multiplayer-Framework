on("resource_started", function()
    if type(ui.page) == "function" then
        ui.page({title="Greeting", rows={{id="hello", label="Say hello here"}}})
    end
end)

on("menu_select", function(row)
    if row == "hello" then ui.notify("Hello from this screen") end
end)
