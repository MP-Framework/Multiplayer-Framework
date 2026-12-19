#![allow(unused_imports)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{Value, Variadic};
use serde_json::json;

use super::super::*;
use super::helpers::*;
use crate::to_json;

/// Where the mod gives the game's own `IsPedDeadOrDying` (dying counts), the
/// dead-only alias does not replace it.
#[test]
fn the_games_dead_or_dying_wins_over_the_alias() {
    let (vm, _) = vm_with("radar", false, &Info::default(), None, |vm, _| {
        vm.load(
            "mocks",
            "__fivem.game = { PlayerPedId = function() return 77 end, IsEntityDead = function() return false end, IsPedDeadOrDying = function(e) return e == 77 end }",
        )
        .unwrap();
    });
    vm.load_fivem("d.lua", "GOT = { IsPedDeadOrDying(PlayerPedId(), true), IsPlayerDead(PlayerId()) }").unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!([true, false]));
}

#[test]
fn quat_type_rotation_inverse_and_slerp() {
    let (vm, _) = vm(true, &Info::default());
    assert_eq!(
        vm.eval(
            r#"
            local id = quat()
            local half = math.pi / 4
            local rz = quat(math.cos(half), 0, 0, math.sin(half))
            local rotated = rz * vector3(1, 0, 0)
            local back = inv(rz) * rotated
            local mid = slerp(id, rz, 0.5)
            local q25_unit = slerp(id, rz, 0.25)
            local q25_scaled = slerp(3 * id, 5 * rz, 0.25)
            local q25_neg_scaled = slerp(3 * id, -5 * rz, 0.25)
            local slerp_zero_ok = pcall(slerp, quat(0, 0, 0, 0), rz, 0.25)
            local from_vecs = quat(vector3(1, 0, 0), vector3(0, 1, 0))
            local rot2 = from_vecs * vector3(1, 0, 0)
            local scaled_rot = (2 * rz) * vector3(1, 0, 0)
            local raw_nonunit = quat(2, 0, 0, 2) * vector3(1, 0, 0)
            local zero_ok = pcall(function() return quat(0, 0, 0, 0) * vector3(1, 0, 0) end)
            return {
                type(rz),
                tostring(id),
                math.abs(rotated.x) < 1e-6 and math.abs(rotated.y - 1) < 1e-6 and math.abs(rotated.z) < 1e-6,
                math.abs(back.x - 1) < 1e-6 and math.abs(back.y) < 1e-6,
                math.abs(#mid - 1) < 1e-6,
                math.abs(rot2.x) < 1e-6 and math.abs(rot2.y - 1) < 1e-6,
                rz * inv(rz) == id or math.abs((rz * inv(rz)).w - 1) < 1e-6,
                math.abs(scaled_rot.x) < 1e-6 and math.abs(scaled_rot.y - 1) < 1e-6 and math.abs(#scaled_rot - 1) < 1e-6,
                math.abs(raw_nonunit.x) < 1e-6 and math.abs(raw_nonunit.y - 1) < 1e-6 and math.abs(#raw_nonunit - 1) < 1e-6,
                zero_ok,
                #(q25_scaled - q25_unit) < 1e-6 and math.abs(#q25_scaled - 1) < 1e-6,
                #(q25_neg_scaled - q25_unit) < 1e-6 and math.abs(#q25_neg_scaled - 1) < 1e-6,
                slerp_zero_ok,
            }
            "#
        )
        .unwrap(),
        json!(["quat", "quat(1, 0, 0, 0)", true, true, true, true, true, true, true, false, true, true, false])
    );
}

#[test]
fn entity_matrix_and_world_to_local_offset_match_rotation() {
    let (vm, _) = vm_with("mat", false, &Info::default(), None, |vm, _| {
        vm.load(
            "mocks",
            r#"
            __fivem.game = {
                GetEntityCoords = function() return 10, 20, 5 end,
                GetEntityRotation = function() return 0, 0, 90 end,
            }
            "#,
        )
        .unwrap();
    });
    vm.load_fivem(
        "mat.lua",
        r#"
        local f, r, u, p = GetEntityMatrix(1)
        local off = GetOffsetFromEntityGivenWorldCoords(1, 8, 23, 7)
        local function close(a, b) return math.abs(a - b) < 1e-5 end
        assert(close(f.x, -1) and close(f.y, 0) and close(f.z, 0))
        assert(close(r.x, 0) and close(r.y, 1) and close(r.z, 0))
        assert(close(u.x, 0) and close(u.y, 0) and close(u.z, 1))
        assert(close(p.x, 10) and close(p.y, 20) and close(p.z, 5))
        -- World (8, 23, 7) minus (10, 20, 5) = (-2, 3, 2); right=(0,1,0)->3, forward=(-1,0,0)->2, up=(0,0,1)->2
        assert(close(off.x, 3) and close(off.y, 2) and close(off.z, 2))
        "#,
    )
    .unwrap();
}

#[test]
fn point_in_angled_area_checks_width_length_and_optional_z() {
    let (vm, _) = vm_with("area", true, &Info::default(), None, |_, _| {});
    vm.load_fivem(
        "area.lua",
        r#"
        -- Diagonal segment (0,0,0) -> (10,10,10), width 4 (half-width 2)
        GOT = {
            IsPointInAngledArea(5, 5, 5, 0, 0, 0, 10, 10, 10, 4, false, true),
            IsPointInAngledArea(4, 6, 5, 0, 0, 0, 10, 10, 10, 4, false, true),
            IsPointInAngledArea(2, 8, 5, 0, 0, 0, 10, 10, 10, 4, false, true),
            IsPointInAngledArea(5, 5, 50, 0, 0, 0, 10, 10, 10, 4, false, false),
            IsPointInAngledArea(5, 5, 50, 0, 0, 0, 10, 10, 10, 4, false, true),
            IsPointInAngledArea(-1, -1, 5, 0, 0, 0, 10, 10, 10, 4, false, true),
        }
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!([true, true, false, true, false, false]));
}

#[test]
fn server_entity_model_parses_hex_string_and_kind_checks() {
    let (vm, _) = vm_with("entmod", true, &Info::default(), None, |vm, _| {
        vm.load(
            "srv",
            r#"
            function players() return { { id = 3, name = "A" } } end
            local OBJS = {
                [7] = { id = 7, kind = "vehicle", model = "006fb8715d528cae" },
                [8] = { id = 8, kind = "vehicle", model = "nothex" },
            }
            function objects() return { OBJS[7], OBJS[8] } end
            function object(id) return OBJS[id] end
            "#,
        )
        .unwrap();
    });
    vm.load_fivem(
        "entmod.lua",
        r#"
        local veh = GetAllVehicles()[1]
        local bad = GetAllVehicles()[2]
        local ped = GetAllPeds()[1]
        -- 0x006fb8715d528cae masked to low 53 bits: (0x006fb871 % 2^21) * 2^32 + 0x5d528cae
        local expected = (0x006fb871 % 2^21) * 2^32 + 0x5d528cae
        assert(GetEntityModel(veh) == expected)
        assert(GetEntityModel(bad) == 0)
        assert(GetEntityModel(999) == 0)
        assert(IsEntityAVehicle(veh) == true and IsEntityAPed(veh) == false and IsEntityAnObject(veh) == false)
        assert(IsEntityAPed(ped) == true and IsEntityAVehicle(ped) == false)
        "#,
    )
    .unwrap();
}

#[test]
fn entity_at_coord_and_in_area_check_bounds() {
    let (vm, _) = vm_with("atarea", false, &Info::default(), None, |vm, _| {
        vm.load(
            "mocks",
            r#"
            __fivem.game = {
                GetEntityCoords = function() return 5, 10, 2 end,
            }
            "#,
        )
        .unwrap();
    });
    vm.load_fivem(
        "atarea.lua",
        r#"
        GOT = {
            IsEntityAtCoord(1, 6, 9, 2, 1.5, 1.5, 0.5),
            IsEntityAtCoord(1, 6, 9, 5, 1.5, 1.5, 0.5),
            IsEntityInArea(1, 0, 0, 0, 10, 20, 5),
            IsEntityInArea(1, 6, 0, 0, 10, 20, 5),
        }
        "#,
    )
    .unwrap();
    assert_eq!(vm.eval("return GOT").unwrap(), json!([true, false, true, false]));
}

#[test]
fn closest_ped_skips_own_ped_and_closest_vehicle_and_object() {
    let (vm, _) = vm_with("closest", false, &Info::default(), None, |vm, _| {
        vm.load(
            "mocks",
            r#"
            __fivem.game = {
                PlayerPedId = function() return 10 end,
                GetEntityCoords = function(e)
                    if e == 10 then return 0, 0, 0 end
                    if e == 11 then return 3, 0, 0 end
                    if e == 12 then return 8, 0, 0 end
                    if e == 21 then return 2, 0, 0 end
                    if e == 22 then return 5, 0, 0 end
                    return 50, 0, 0
                end,
                GetEntityModel = function(e) return if e == 21 then 100 else 200 end,
                _peds = function() return { 10, 11, 12 } end,
                _vehicles = function() return { 21, 22 } end,
            }
            "#,
        )
        .unwrap();
    });
    vm.load_fivem(
        "closest.lua",
        r#"
        local found, ped = GetClosestPed(0, 0, 0, 10.0)
        assert(found == true and ped == 11)
        assert(GetClosestVehicle(0, 0, 0, 10.0, 0) == 21)
        assert(GetClosestVehicle(0, 0, 0, 10.0, 200) == 22)
        assert(GetClosestObjectOfType(0, 0, 0, 10.0, 0) == 0)
        "#,
    )
    .unwrap();
}

#[test]
fn entity_speed_vector_forward_xy_upright_and_population_type() {
    let (vm, _) = vm_with("entvec", false, &Info::default(), None, |vm, _| {
        vm.load(
            "mocks",
            r#"
            __fivem.game = {
                DoesEntityExist = function(e) return e == 1 end,
                GetEntityCoords = function() return 0, 0, 0 end,
                GetEntityRotation = function() return 0, 0, 90 end,
                GetEntityVelocity = function() return 0, 5, 0 end,
                GetEntityForwardVector = function() return 0.6, -0.8, 0 end,
                GetEntityPitch = function(e) return if e == 1 then 0 else 180 end,
                GetEntityRoll = function() return 0 end,
                GetEntitySpeed = function() return 0.01 end,
            }
            "#,
        )
        .unwrap();
    });
    vm.load_fivem(
        "entvec.lua",
        r#"
        local function close(a, b) return math.abs(a - b) < 1e-4 end
        local sv = GetEntitySpeedVector(1, true)
        assert(close(sv.x, 5) and close(sv.y, 0) and close(sv.z, 0))
        assert(close(GetEntityForwardX(1), 0.6) and close(GetEntityForwardY(1), -0.8))
        assert(close(GetEntityUprightValue(1), 1.0))
        assert(IsEntityUpright(1, 45.0) == true and IsEntityUpsidedown(1) == false)
        assert(IsPedStopped(1) == true)
        assert(GetEntityPopulationType(1) == 7 and GetEntityPopulationType(99) == 0)
        "#,
    )
    .unwrap();
}

#[test]
fn ped_in_model_checks_vehicle_model_and_vehicle_kinds() {
    let (vm, _) = vm_with("pedmod", false, &Info::default(), None, |vm, _| {
        vm.load(
            "mocks",
            r#"
            __fivem.game = {
                DoesEntityExist = function(e) return e == 1 or e == 2 end,
                GetVehiclePedIsIn = function(ped) return if ped == 1 then 50 else 0 end,
                GetEntityModel = function(e)
                    if e == 50 then return GetHashKey("police") end
                    return GetHashKey("ped_model")
                end,
                IsThisModelACar = function(m) return m == GetHashKey("police") end,
                IsThisModelAHeli = function() return false end,
                IsThisModelAPlane = function() return false end,
                IsPedDeadOrDying = function(ped) return ped == 2 end,
            }
            "#,
        )
        .unwrap();
    });
    vm.load_fivem(
        "pedmod.lua",
        r#"
        assert(IsPedInModel(1, GetHashKey("police")) == true)
        assert(IsPedInModel(1, "police") == true)
        assert(IsPedInModel(1, "ped_model") == false)
        assert(IsPedInModel(2, "police") == false)
        assert(IsPedInAnyCar(1) == true and IsPedInAnyCar(2) == false)
        assert(IsPedInFlyingVehicle(1) == false)
        assert(IsPedFatallyInjured(2) == true and IsPedFatallyInjured(1) == false)
        "#,
    )
    .unwrap();
}

#[test]
fn freeze_state_and_ragdoll_ignore_non_finite_push() {
    let (vm, _) = vm_with("rag", false, &Info::default(), None, |vm, _| {
        vm.load(
            "mocks",
            r#"
            RAG_CALLS = {}
            __fivem.game = {
                PlayerPedId = function() return 1 end,
            }
            ped = {
                set = function() end,
                ragdoll = function(ms, opts)
                    table.insert(RAG_CALLS, { ms = ms, has_push = opts ~= nil and opts.push ~= nil })
                    return true
                end,
            }
            "#,
        )
        .unwrap();
    });
    vm.load_fivem(
        "rag.lua",
        r#"
        FreezeEntityPosition(1, true)
        assert(IsEntityPositionFrozen(1) == true)
        FreezeEntityPosition(1, false)
        assert(IsEntityPositionFrozen(1) == false)
        assert(SetPedToRagdoll(1, 50) == true)
        assert(SetPedToRagdollWithFall(1, 1500, 1500, 1, 0, math.huge, 0) == true)
        assert(SetPedToRagdollWithFall(1, 1500, 1500, 1, 0, 5, 0) == true)
        "#,
    )
    .unwrap();
    assert_eq!(
        vm.eval("return RAG_CALLS").unwrap(),
        json!([
            { "ms": 250, "has_push": false },
            { "ms": 1500, "has_push": false },
            { "ms": 1500, "has_push": true }
        ])
    );
}
