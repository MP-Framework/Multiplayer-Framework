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
    TriggerClientEvent('meetup:go', source, json.decode(saved))
end, false)

RegisterCommand('meetcar', function(source)
    TriggerClientEvent('meetup:car', source, 'sultan')
end, false)
