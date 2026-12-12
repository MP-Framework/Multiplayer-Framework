//! A whole FiveM resource, as its author made it: the Wraith ARS 2X police
//! radar (github.com/WolfKnight98/wk_wars2x, MIT), in a made-up street.
//! Give its folder in SIXM_FIVEM_RADAR; without it there is nothing to run.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{Value, Variadic};
use serde_json::{Value as Json, json};
use sixm_script::fivem::Manifest;
use sixm_script::{Limits, Vm, to_json, to_lua};

/// Our police car, one coming at us and one behind going our way:
/// (number, y, heading, m/s).
const CARS: [(f64, f64, f64, f64); 3] = [(1.0, 0.0, 0.0, 20.0), (2.0, 80.0, 180.0, 30.0), (3.0, -60.0, 2.0, 25.0)];

struct Radar {
    vm: Vm,
    page: Rc<RefCell<Vec<Json>>>,
    sent: Rc<RefCell<Vec<(String, Vec<Json>)>>>,
    log: Rc<RefCell<Vec<String>>>,
}

fn number(v: &Value) -> f64 {
    v.as_f64().or_else(|| v.as_integer().map(|i| i as f64)).unwrap_or(0.0)
}
fn car(v: &Value) -> Option<(f64, f64, f64, f64)> {
    CARS.into_iter().find(|c| c.0 == number(v))
}

fn load(dir: &Path, kept: &Path) -> Radar {
    let said = Manifest::read(&std::fs::read_to_string(dir.join("fxmanifest.lua")).unwrap()).unwrap();
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    let l = log.clone();
    let vm = Vm::new("wk_wars2x", Limits { per_call: Duration::from_millis(500), ..Limits::CLIENT }, move |s| l.borrow_mut().push(s)).unwrap();
    let (page, sent): (Rc<RefCell<Vec<Json>>>, Rc<RefCell<Vec<(String, Vec<Json>)>>>) = Default::default();
    let s = sent.clone();
    vm.function("net", "emit", move |lua, (name, args): (String, Variadic<Value>)| {
        s.borrow_mut().push((name, to_json(lua, args)?));
        Ok(())
    })
    .unwrap();
    vm.function("", "me", |lua, ()| to_lua(lua, &json!({"id": 7, "name": "me"}))).unwrap();
    vm.function("", "players", |lua, ()| to_lua(lua, &json!([]))).unwrap();
    vm.function("", "player", |_, _: Value| Ok(Value::Nil)).unwrap();
    vm.function("", "execute", |_, _: String| Ok(())).unwrap();
    vm.function("ui", "notify", |_, _: Variadic<Value>| Ok(())).unwrap();
    vm.function("files", "read", |_, _: String| Ok(Value::Nil)).unwrap();
    vm.function("input", "overlay_busy", |_, ()| Ok(false)).unwrap();
    vm.function("input", "has_key", |_, _: String| Ok(true)).unwrap();
    for f in ["pressed", "down"] {
        vm.function("input", f, |lua, k: String| Ok(lua.named_registry_value::<Option<String>>("key")? == Some(k))).unwrap();
    }
    vm.set("CLIENT", true).unwrap();
    vm.enable_nui_callbacks().unwrap();
    let p = page.clone();
    vm.function("", "SendNUIMessage", move |_, v: Value| {
        p.borrow_mut().push(sixm_script::nui::message(v)?);
        Ok(true)
    })
    .unwrap();
    vm.function("", "SetNuiFocus", |_, _: (bool, bool)| Ok(true)).unwrap();
    vm.function("__fivem", "others", |_, _: Variadic<Value>| Ok(())).unwrap();
    vm.fivem_kvp(kept.to_owned()).unwrap();

    let g = vm.lua().create_table().unwrap();
    macro_rules! give {
        ($name:literal, |$a:tt : $t:ty| $b:expr) => {
            g.raw_set($name, vm.lua().create_function(move |_, $a: $t| Ok($b)).unwrap()).unwrap()
        };
    }
    give!("PlayerPedId", |(): ()| 100);
    give!("DoesEntityExist", |e: Value| car(&e).is_some() || number(&e) == 100.0);
    give!("IsEntityAVehicle", |e: Value| car(&e).is_some());
    give!("GetVehiclePedIsIn", |_a: Variadic<Value>| 1);
    give!("GetPedInVehicleSeat", |(v, seat): (Value, i32)| if number(&v) == 1.0 && seat == -1 { 100 } else { 0 });
    give!("GetVehicleClass", |v: Value| if number(&v) == 1.0 { 18 } else { 1 });
    give!("IsPauseMenuActive", |(): ()| false);
    give!("IsPedGettingIntoAVehicle", |_e: Value| false);
    give!("GetVehiclePedIsEntering", |_e: Value| 0);
    give!("IsPedAPlayer", |e: Value| number(&e) == 100.0);
    give!("NetworkGetPlayerIndexFromPed", |_e: Value| 7);
    give!("GetEntityCoords", |e: Value| (0.0, car(&e).map_or(0.0, |c| c.1), 0.0));
    give!("GetEntityHeading", |e: Value| car(&e).map_or(0.0, |c| c.2));
    give!("GetEntitySpeed", |e: Value| car(&e).map_or(0.0, |c| c.3));
    give!("GetEntityPitch", |_e: Value| 0.0);
    give!("GetEntityModel", |e: Value| number(&e) + 5000.0);
    give!("GetModelDimensions", |_e: Value| (-1.0, -2.5, -0.7, 1.0, 2.5, 0.9));
    for f in ["IsThisModelABoat", "IsThisModelAHeli", "IsThisModelAPlane", "IsVehiclePreviouslyOwnedByPlayer"] {
        g.raw_set(f, vm.lua().create_function(|_, _: Value| Ok(false)).unwrap()).unwrap();
    }
    give!("GetOffsetFromEntityInWorldCoords", |(e, x, y, z): (Value, f64, f64, f64)| (x, car(&e).map_or(0.0, |c| c.1) + y, z));
    give!("HasEntityClearLosToEntity", |_a: Variadic<Value>| true);
    give!("GetVehicleMaxNumberOfPassengers", |_e: Value| 3);
    give!("GetVehicleNumberPlateText", |e: Value| format!("CAR {}", number(&e)));
    give!("GetVehicleNumberPlateTextIndex", |_e: Value| 0);
    give!("StartShapeTestCapsule", |a: Variadic<Value>| if number(&a[4]) > 0.0 { 2 } else { 3 });
    give!("GetShapeTestResult", |h: Value| (2, 1, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, number(&h)));
    give!("_vehicles", |(): ()| vec![1, 2, 3]);
    vm.api("__fivem").raw_set("game", g).unwrap();
    vm.enable_fivem(&said.info("client")).unwrap();

    let mut sources = Vec::new();
    for path in said.scripts("client") {
        let text = std::fs::read_to_string(dir.join(&path)).unwrap();
        vm.load_fivem(&path, &text).unwrap_or_else(|e| panic!("{path}: {e}"));
        sources.push(text);
    }
    let missing = vm.fivem_missing(sources.iter().map(String::as_str));
    assert!(missing.is_empty(), "sixm lacks {missing:?}");
    Radar { vm, page, sent, log }
}

impl Radar {
    fn run(&self, ms: u64) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            let mut e = self.vm.fire("tick", &[]);
            e.extend(self.vm.tick());
            assert!(e.is_empty(), "{e:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn click(&self, route: &str, data: Json) {
        let answer = Rc::new(RefCell::new(None));
        let a = answer.clone();
        self.vm.dispatch_nui(route, &data, move |v| *a.borrow_mut() = Some(v)).unwrap();
        assert_eq!(*answer.borrow(), Some(Ok(json!("ok"))), "{route}");
    }
    fn press(&self, key: &str) {
        self.vm.lua().set_named_registry_value("key", key).unwrap();
        self.vm.fire("tick", &[]);
        self.vm.lua().set_named_registry_value("key", Value::Nil).unwrap();
        self.run(20);
    }
    fn last(&self, kind: &str) -> Option<Json> {
        self.page.borrow().iter().rev().find(|m| m["_type"] == kind).cloned()
    }
}

#[test]
fn the_police_radar_runs_unchanged() {
    let Some(dir) = std::env::var_os("SIXM_FIVEM_RADAR").map(PathBuf::from) else { return };
    let kept = std::env::temp_dir().join(format!("sixm-radar-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&kept);
    let r = load(&dir, &kept);
    r.run(1200);
    assert!(r.last("setUiDefaults").is_some(), "a first run has the page's defaults");

    r.press("f5");
    assert!(r.last("openRemote").is_some(), "F5 opens the remote");
    r.click("toggleRadarDisplay", json!({}));
    r.click("togglePlateReaderDisplay", json!({}));
    r.click("togglePower", json!({}));
    r.run(2100);
    assert!(r.last("poweredUp").is_some());
    for ant in ["front", "rear"] {
        r.click("toggleAntenna", json!({"value": ant}));
        r.click("setAntennaMode", json!({"value": ant, "mode": 3}));
    }
    r.run(4200);
    let now = r.last("update").expect("speeds reach the page");
    // 20, 30 and 25 m/s in mph; 1 is coming, 2 is going away (as the page has them).
    assert_eq!(now["speed"], "¦45", "{now}");
    assert_eq!(now["antennas"]["front"][0], json!({"speed": "¦67", "dir": 2}), "{now}");
    assert_eq!(now["antennas"]["rear"][0], json!({"speed": "¦56", "dir": 1}), "{now}");
    let plate = r.last("changePlate").expect("plates reach the page");
    assert!(plate["plate"].as_str().unwrap().starts_with("CAR "), "{plate}");
    assert!(r.sent.borrow().iter().any(|(n, a)| n == "wk:onPlateScanned" && a[1].as_str().unwrap().starts_with("CAR ")));

    r.press("numpad8");
    let lock = r.last("antennaLock").unwrap();
    assert_eq!((&lock["ant"], &lock["state"]), (&json!("front"), &json!(true)));

    // What the player sets stays for the next time.
    r.click("saveUiData", json!({"remote": {"left": "10px"}}));
    r.click("closeRemote", json!({}));
    drop(r);
    let r = load(&dir, &kept);
    r.run(1200);
    assert_eq!(r.last("loadUiSettings").unwrap()["data"]["remote"]["left"], "10px");
    assert!(r.log.borrow().iter().any(|l| l.contains("Saved UI settings data loaded")));
    let _ = std::fs::remove_file(&kept);
}
