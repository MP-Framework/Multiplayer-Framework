RegisterNetEvent('meetup:go', function(at)
    SetEntityCoords(PlayerPedId(), at.x, at.y, at.z)
end)

RegisterNetEvent('meetup:car', function(name)
    local model = GetHashKey(name)
    RequestModel(model)
    while not HasModelLoaded(model) do Wait(0) end
    local ped = PlayerPedId()
    local car = CreateVehicle(model, GetEntityCoords(ped), GetEntityHeading(ped), true, false)
    TaskWarpPedIntoVehicle(ped, car, -1)
end)
