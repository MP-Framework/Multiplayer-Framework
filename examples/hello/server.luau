register_command("demohello", function(id)
    if id == 0 then return print("Hello from the server") end
    local p = player(id)
    if p and p.zone == 0 then notice(id, "Hello from the server") end
end, {help="Get a greeting"})
