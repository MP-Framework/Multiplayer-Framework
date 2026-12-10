local preferences = SixMModMenu.new({
    title = "SixM Mod Menu",
    pages = {
        main = {
            title = "Player preferences",
            description = "A working template. Edit the Lua table to build your own resource menu.",
            items = {
                { id = "tips", kind = "toggle", label = "Show tips", value = true,
                  onSelect = function(on) return true, on and "Tips enabled." or "Tips disabled." end },
                { id = "density", kind = "choice", label = "List style", value = "roomy",
                  options = {{id = "roomy", label = "Roomy"}, {id = "compact", label = "Compact"}},
                  onSelect = function(value) return true, "Selected " .. value .. "." end },
                { id = "help", kind = "submenu", label = "Help and controls", page = "help" },
            },
        },
        help = {
            title = "Help and controls",
            items = {
                { id = "key", kind = "button", label = "Show chat key", detail = "Example button with a callback.",
                  onSelect = function() return true, "Press T to open chat, then type /help." end },
            },
        },
    },
})
register_command("modmenu", preferences.toggle, { help = "Open the example NUI mod menu." })
