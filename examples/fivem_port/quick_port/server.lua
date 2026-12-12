local function say(to, text)
    TriggerClientEvent('chat:addMessage', to, { args = { 'Meetup', text } })
end

RegisterCommand('setmeet', function(source)
    local at = GetEntityCoords(GetPlayerPed(source))
    SetResourceKvp('meet', json.encode({ x = at.x, y = at.y, z = at.z }))
    say(-1, 'The meet has moved. Type /meet to go there.')
end, true)

RegisterCommand('meet', function(source)
    local saved = GetResourceKvpString('meet')
    if not saved then return say(source, 'No meet is set yet.') end
    local at = json.decode(saved)
    TriggerEvent('sixm_bridge:teleport', source, at.x, at.y, at.z)
end, false)

RegisterCommand('meetcar', function(source)
    TriggerEvent('sixm_bridge:car', source, '3d45e1e69ec09232')
end, false)
