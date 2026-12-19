#![allow(unused_imports)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{Value, Variadic};
use serde_json::json;

use super::super::*;
use super::helpers::*;
use crate::to_json;

/// FiveM's other ways to ask whether a ped sits in a car read the game's
/// own vehicle of that ped.
#[test]
fn sitting_in_a_car_is_asked_as_fivem_scripts_do() {
    let (vm, _) = game_vm();
    vm.load_fivem(
        "c.lua",
        r#"
        local me = PlayerPedId()
        local function ask() return { IsPedOnFoot(me), IsPedSittingInAnyVehicle(me), IsPedSittingInVehicle(me, 22), IsPedInVehicle(me, 22, false), IsPedSittingInVehicle(me, 33), IsPedOnFoot(99) } end
        on_foot = ask()
        in_car = 22
        seated = ask()
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return on_foot").unwrap(), json!([true, false, false, false, false, false]));
    assert_eq!(vm.eval("return seated").unwrap(), json!([false, true, true, true, false, false]));
}

/// FiveM's questions about what kind of vehicle a ped is in read the
/// model of the game's own vehicle of that ped.
#[test]
fn the_kind_of_vehicle_is_asked_as_fivem_scripts_do() {
    let (vm, _) = vm_with("radar", false, &Info::default(), None, |vm, _| {
        vm.function("", "__log", |_, _: Variadic<Value>| Ok(())).unwrap();
        vm.function("input", "has_key", |_, _: String| Ok(true)).unwrap();
        vm.load("mocks", GAME_MOCKS).unwrap();
        vm.load(
            "kinds",
            r#"
        local models = { [22] = 1, [23] = 2, [24] = 3, [25] = 4, [26] = 5, [27] = 6 }
        local g = __fivem.game
        g.GetEntityModel = function(e) return models[e] or 0 end
        g.IsThisModelAHeli = function(m) return m == 1 end
        g.IsThisModelAPlane = function(m) return m == 2 end
        g.IsThisModelABoat = function(m) return m == 3 end
        g.IsThisModelAJetski = function(m) return m == 4 end
        g.GetVehicleClass = function(v) return if v == 26 then 8 elseif v == 27 then 13 else 1 end
        g.GetPlayerPed = function(p) return if p == 3 or p == -1 then 11 else 0 end
        g.IsEntityDead = function(e) return e == 11 and dead == true end
        "#,
        )
        .unwrap();
    });
    vm.load_fivem(
        "c.lua",
        r#"
        local me = PlayerPedId()
        local function ask() return { IsPedInAnyHeli(me), IsPedInAnyPlane(me), IsPedInAnyBoat(me), IsPedOnAnyBike(me) } end
        seen = { ask() }
        for _, v in { 22, 23, 24, 25, 26, 27, 33 } do
            in_car = v
            table.insert(seen, ask())
        end
        playing = { IsPlayerPlaying(PlayerId()), IsPlayerPlaying(5) }
        dead = true
        table.insert(playing, IsPlayerPlaying(PlayerId()))
        "#,
    )
    .unwrap();
    let no = json!([false, false, false, false]);
    assert_eq!(
        vm.eval("return seen").unwrap(),
        json!([
            no,
            [true, false, false, false],
            [false, true, false, false],
            [false, false, true, false],
            [false, false, true, false],
            [false, false, false, true],
            [false, false, false, true],
            no
        ])
    );
    assert_eq!(vm.eval("return playing").unwrap(), json!([true, false, false]));
}

/// FiveM's engine, repair and body health go through sixm's car functions,
/// for the car the player drives (or is in, to read) only.
#[test]
fn car_calls_go_through_sixms_car_functions() {
    let (vm, said) = game_vm();
    vm.load_fivem(
        "c.lua",
        r#"
        in_car, driver, car_body = 22, true, 0.75
        SetVehicleEngineOn(22, false, true, true)
        SetVehicleEngineOn(22, true, false)
        SetVehicleFixed(22)
        SetVehicleEngineOn(33, false, true, true)
        SetVehicleFixed(33)
        got = { GetVehicleBodyHealth(22), GetVehicleBodyHealth(33) }
        driver = false
        SetVehicleEngineOn(22, false, true, true)
        SetVehicleFixed(22)
        table.insert(got, GetVehicleBodyHealth(22))
        in_car = nil
        table.insert(got, GetVehicleBodyHealth(22))
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return got").unwrap(), json!([750, 1000, 750, 1000]));
    assert_eq!(
        logged(&said),
        vec![
            ("car.engine".into(), vec![json!(false)]),
            ("car.engine".into(), vec![json!(true)]),
            ("car.repair".into(), vec![]),
        ]
    );
}

/// FiveM's door numbers reach `car.door` as sixm's names, for the car the
/// player is in or a shared car by its network ID; another car is left.
#[test]
fn doors_go_through_sixms_car_door() {
    let (vm, said) = game_vm();
    vm.load_fivem(
        "c.lua",
        r#"
        in_car, open_doors = 33, { "front_right", "hood" }
        SetVehicleDoorOpen(33, 1, false, false)
        SetVehicleDoorShut(33, 2, false)
        SetVehicleDoorOpen(22, 5, false, false)
        SetVehicleDoorOpen(44, 0)
        SetVehicleDoorOpen(33, 9)
        got = { GetVehicleDoorAngleRatio(33, 1), GetVehicleDoorAngleRatio(33, 0), GetVehicleDoorAngleRatio(22, 5), GetVehicleDoorAngleRatio(44, 4) }
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return got").unwrap(), json!([1, 0, 1, 0]));
    assert_eq!(
        logged(&said),
        vec![
            ("car.door".into(), vec![Json::Null, json!("front_right"), json!(true)]),
            ("car.door".into(), vec![Json::Null, json!("rear_left"), json!(false)]),
            ("car.door".into(), vec![json!(900), json!("boot"), json!(true)]),
        ]
    );
}

/// FiveM's light calls, one part at a time, reach `car.lights` with every
/// part set so far, for the car the player drives; reads come from it.
#[test]
fn lights_go_through_sixms_car_lights() {
    let (vm, said) = game_vm();
    vm.load_fivem(
        "c.lua",
        r#"
        in_car, driver = 22, true
        SetVehicleIndicatorLights(22, 1, true)
        SetVehicleIndicatorLights(22, 0, true)
        SetVehicleSiren(22, true)
        SetVehicleLights(22, 2)
        SetVehicleIndicatorLights(22, 1, false)
        SetVehicleFullbeam(33, true)
        lights_now = { headlights = true, high_beams = false, siren = 2 }
        got = { IsVehicleSirenOn(22), { GetVehicleLightsState(22) }, IsVehicleSirenOn(33) }
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return got").unwrap(), json!([true, [true, true, false], false]));
    assert_eq!(
        logged(&said),
        vec![
            ("car.lights".into(), vec![json!({"indicators": "left"})]),
            ("car.lights".into(), vec![json!({"indicators": "hazard"})]),
            ("car.lights".into(), vec![json!({"indicators": "hazard", "siren": 1})]),
            ("car.lights".into(), vec![json!({"indicators": "hazard", "siren": 1, "headlights": true})]),
            ("car.lights".into(), vec![json!({"indicators": "right", "siren": 1, "headlights": true})]),
        ]
    );

    // A refused call keeps nothing: the next one sends what is held.
    said.borrow_mut().clear();
    vm.load("t", "lights_ok = false SetVehicleSiren(22, false) SetVehicleIndicatorLights(22, 1, true) lights_ok = true SetVehicleFullbeam(22, true)").unwrap();
    assert_eq!(
        logged(&said),
        vec![
            ("car.lights".into(), vec![json!({"indicators": "right", "siren": 0, "headlights": true})]),
            ("car.lights".into(), vec![json!({"indicators": "hazard", "siren": 1, "headlights": true})]),
            ("car.lights".into(), vec![json!({"indicators": "right", "siren": 1, "headlights": true, "high_beams": true})]),
        ]
    );
    // The script lets its lights go with sixm's own call, still driving:
    // the next FiveM call brings nothing back.
    said.borrow_mut().clear();
    vm.load("t", "car.lights({}) SetVehicleIndicatorLights(22, 1, true)").unwrap();
    assert_eq!(logged(&said), vec![("car.lights".into(), vec![json!({})]), ("car.lights".into(), vec![json!({"indicators": "left"})])]);
    // The host's hold ends (the seat left, or a new driver): the same.
    said.borrow_mut().clear();
    vm.load("t", "held_lights = nil SetVehicleSiren(22, true)").unwrap();
    assert_eq!(logged(&said), vec![("car.lights".into(), vec![json!({"siren": 1})])]);
    // The reads are the driver's.
    vm.load("t", "driver = false").unwrap();
    assert_eq!(vm.eval("return { IsVehicleSirenOn(22), GetVehicleLightsState(22) }").unwrap(), json!([false, false, false, false]));
}

#[test]
fn vehicle_dirt_level_set_and_get() {
    let (vm, _) = vm_with("dirt", false, &Info::default(), None, |vm, _| {
        vm.load("mocks", "__fivem.game = { PlayerPedId = function() return 1 end }").unwrap();
    });
    vm.load_fivem(
        "dirt.lua",
        r#"
        local a = GetVehicleDirtLevel(31)
        SetVehicleDirtLevel(31, 7.5)
        local b = GetVehicleDirtLevel(31)
        SetVehicleDirtLevel(31, 25)
        local c = GetVehicleDirtLevel(31)
        SetVehicleDirtLevel(31, 0 / 0)
        local d = GetVehicleDirtLevel(31)
        SetVehicleDirtLevel(0, 5.0)
        local e = GetVehicleDirtLevel(0)
        GOT = { a, b, c, d, e }
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!([0, 7.5, 15, 15, 0]));

}

#[test]
fn set_vehicle_number_plate_text_index_is_a_noop_matching_host_getter() {
    let (vm, _) = vm_with("plti", false, &Info::default(), None, |vm, _| {
        vm.load(
            "mocks",
            "__fivem.game = { PlayerPedId = function() return 1 end, GetVehicleNumberPlateTextIndex = function() return 0 end }",
        )
        .unwrap();
    });
    vm.load_fivem(
        "plti.lua",
        r#"
        SetVehicleNumberPlateTextIndex(66, 3)
        GOT = GetVehicleNumberPlateTextIndex(66)
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!(0));

}

#[test]
fn set_vehicle_has_been_owned_by_player_is_a_noop_matching_host_getter() {
    let (vm, _) = vm_with("vown", false, &Info::default(), None, |vm, _| {
        vm.load(
            "mocks",
            "__fivem.game = { PlayerPedId = function() return 1 end, IsVehiclePreviouslyOwnedByPlayer = function() return false end }",
        )
        .unwrap();
    });
    vm.load_fivem(
        "vown.lua",
        r#"
        SetVehicleHasBeenOwnedByPlayer(66, true)
        GOT = IsVehiclePreviouslyOwnedByPlayer(66)
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!(false));

}

#[test]
fn vehicle_colours_set_and_get_round_trip() {
    let (vm, _) = vm_with("vcol", false, &Info::default(), None, |vm, _| {
        vm.load("mocks", "__fivem.game = { PlayerPedId = function() return 1 end }").unwrap();
    });
    vm.load_fivem(
        "vcol.lua",
        r#"
        local p0, s0 = GetVehicleColours(44)
        SetVehicleColours(44, 12, 34)
        local p1, s1 = GetVehicleColours(44)
        GOT = { p0, s0, p1, s1 }
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!([0, 0, 12, 34]));

}

#[test]
fn vehicle_extra_colours_set_and_get_round_trip() {
    let (vm, _) = vm_with("vxcol", false, &Info::default(), None, |vm, _| {
        vm.load("mocks", "__fivem.game = { PlayerPedId = function() return 1 end }").unwrap();
    });
    vm.load_fivem(
        "vxcol.lua",
        r#"
        local p0, w0 = GetVehicleExtraColours(44)
        SetVehicleExtraColours(44, 5, 112)
        local p1, w1 = GetVehicleExtraColours(44)
        GOT = { p0, w0, p1, w1 }
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!([0, 0, 5, 112]));

}

#[test]
fn vehicle_window_tint_set_and_get_clamps_range() {
    let (vm, _) = vm_with("vtint", false, &Info::default(), None, |vm, _| {
        vm.load("mocks", "__fivem.game = { PlayerPedId = function() return 1 end }").unwrap();
    });
    vm.load_fivem(
        "vtint.lua",
        r#"
        local a = GetVehicleWindowTint(44)
        SetVehicleWindowTint(44, 3)
        local b = GetVehicleWindowTint(44)
        SetVehicleWindowTint(44, 99)
        local c = GetVehicleWindowTint(44)
        GOT = { a, b, c }
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!([0, 3, 6]));

}

#[test]
fn vehicle_wheel_type_set_and_get_clamps_range() {
    let (vm, _) = vm_with("vwht", false, &Info::default(), None, |vm, _| {
        vm.load("mocks", "__fivem.game = { PlayerPedId = function() return 1 end }").unwrap();
    });
    vm.load_fivem(
        "vwht.lua",
        r#"
        local a = GetVehicleWheelType(44)
        SetVehicleWheelType(44, 7)
        local b = GetVehicleWheelType(44)
        SetVehicleWheelType(44, 99)
        local c = GetVehicleWheelType(44)
        GOT = { a, b, c }
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!([0, 7, 12]));

}

#[test]
fn vehicle_mod_kit_and_mods_round_trip() {
    let (vm, _) = vm_with("vmod", false, &Info::default(), None, |vm, _| {
        vm.load("mocks", "__fivem.game = { PlayerPedId = function() return 1 end }").unwrap();
    });
    vm.load_fivem(
        "vmod.lua",
        r#"
        local a = GetVehicleMod(44, 11)
        SetVehicleModKit(44, 0)
        SetVehicleMod(44, 11, 3, false)
        local b = GetVehicleMod(44, 11)
        local n = GetNumVehicleMods(44, 11)
        GOT = { a, b, n }
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!([-1, 3, 0]));

}

#[test]
fn toggle_vehicle_mod_and_is_toggle_mod_on_round_trip() {
    let (vm, _) = vm_with("vtog", false, &Info::default(), None, |vm, _| {
        vm.load("mocks", "__fivem.game = { PlayerPedId = function() return 1 end }").unwrap();
    });
    vm.load_fivem(
        "vtog.lua",
        r#"
        local a = IsToggleModOn(44, 18)
        ToggleVehicleMod(44, 18, true)
        local b = IsToggleModOn(44, 18)
        ToggleVehicleMod(44, 18, false)
        local c = IsToggleModOn(44, 18)
        GOT = { a, b, c }
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!([false, true, false]));

}

#[test]
fn vehicle_livery_set_and_get_round_trip() {
    let (vm, _) = vm_with("vliv", false, &Info::default(), None, |vm, _| {
        vm.load("mocks", "__fivem.game = { PlayerPedId = function() return 1 end }").unwrap();
    });
    vm.load_fivem(
        "vliv.lua",
        r#"
        local a = GetVehicleLivery(44)
        SetVehicleLivery(44, 2)
        local b = GetVehicleLivery(44)
        GOT = { a, b }
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!([-1, 2]));

}

#[test]
fn vehicle_neon_lights_and_colour_round_trip() {
    let (vm, _) = vm_with("vneon", false, &Info::default(), None, |vm, _| {
        vm.load("mocks", "__fivem.game = { PlayerPedId = function() return 1 end }").unwrap();
    });
    vm.load_fivem(
        "vneon.lua",
        r#"
        local e0 = IsVehicleNeonLightEnabled(44, 2)
        SetVehicleNeonLightEnabled(44, 2, true)
        local e1 = IsVehicleNeonLightEnabled(44, 2)
        SetVehicleNeonLightsColour(44, 10, 200, 300)
        local r, g, b = GetVehicleNeonLightsColour(44)
        GOT = { e0, e1, r, g, b }
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!([false, true, 10, 200, 255]));

}

#[test]
fn vehicle_xenon_lights_color_round_trip() {
    let (vm, _) = vm_with("vxen", false, &Info::default(), None, |vm, _| {
        vm.load("mocks", "__fivem.game = { PlayerPedId = function() return 1 end }").unwrap();
    });
    vm.load_fivem(
        "vxen.lua",
        r#"
        local a = GetVehicleXenonLightsColor(44)
        SetVehicleXenonLightsColor(44, 8)
        local b = GetVehicleXenonLightsColor(44)
        GOT = { a, b }
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!([255, 8]));

}

#[test]
fn vehicle_tyre_smoke_color_round_trip() {
    let (vm, _) = vm_with("vsmk", false, &Info::default(), None, |vm, _| {
        vm.load("mocks", "__fivem.game = { PlayerPedId = function() return 1 end }").unwrap();
    });
    vm.load_fivem(
        "vsmk.lua",
        r#"
        local r0, g0, b0 = GetVehicleTyreSmokeColor(44)
        SetVehicleTyreSmokeColor(44, 255, 64, 0)
        local r1, g1, b1 = GetVehicleTyreSmokeColor(44)
        GOT = { r0, g0, b0, r1, g1, b1 }
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!([255, 255, 255, 255, 64, 0]));

}

#[test]
fn set_vehicle_body_health_is_a_noop_leaving_car_health_unchanged() {
    let (vm, _) = vm_with("vbh", false, &Info::default(), None, |vm, _| {
        vm.load("mocks", "__fivem.game = { PlayerPedId = function() return 1 end, GetVehiclePedIsIn = function() return 44 end }").unwrap();
        vm.load("car", "car = { health = function() return { body = 0.5 } end }").unwrap();
    });
    vm.load_fivem(
        "vbh.lua",
        r#"
        SetVehicleBodyHealth(44, 1000.0)
        GOT = GetVehicleBodyHealth(44)
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!(500));
}
