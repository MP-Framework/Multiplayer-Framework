use mlua::{LuaSerdeExt, Value};
use serde_json::{Value as Json, json};
use sixm_script::{Limits, Vm};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const ROSTER: &str = include_str!("../../../apps/sixm-server/resources/roster/client.luau");

#[test]
fn roster_routes_backtick_and_controller_and_chunks_a_full_session() {
    let vm = Vm::new("roster-test", Limits::CLIENT, |_| {}).unwrap();
    vm.enable_nui_callbacks().unwrap();
    let pressed = Rc::new(Cell::new(true));
    let key = pressed.clone();
    vm.function("input", "pressed", move |_, name: String| {
        assert_eq!(name, "grave");
        Ok(key.get())
    })
    .unwrap();
    vm.function("input", "has_key", |_, name: String| Ok(name == "grave"))
        .unwrap();
    let pad = Rc::new(Cell::new(false));
    let button = pad.clone();
    vm.function("input", "pad_pressed", move |_, name: String| {
        assert_eq!(name, "rb+down");
        Ok(button.get())
    })
    .unwrap();
    let busy = Rc::new(Cell::new(true));
    let overlay = busy.clone();
    vm.function("input", "overlay_busy", move |_, ()| Ok(overlay.get()))
        .unwrap();
    vm.function("", "IsNuiReady", |_, ()| Ok(true)).unwrap();
    vm.function("", "SetNuiFocusKeepInput", |_, keep: bool| {
        assert!(!keep);
        Ok(true)
    })
    .unwrap();
    let focused = Rc::new(Cell::new(false));
    let focus = focused.clone();
    vm.function("", "SetNuiFocus", move |_, (k, c): (bool, bool)| {
        assert_eq!(k, c);
        focus.set(k);
        Ok(true)
    })
    .unwrap();
    let focus = focused.clone();
    vm.function("", "IsNuiFocused", move |_, ()| Ok(focus.get()))
        .unwrap();
    vm.function("", "me", |lua, ()| lua.to_value(&json!({"id":318})))
        .unwrap();
    vm.function("", "players", |lua, ()| {
        let roster: Vec<_> = (1..=500)
            .map(|id| json!({"id":id,"name":format!("Player {id}"),"key":"never sent"}))
            .collect();
        lua.to_value(&roster)
    })
    .unwrap();
    vm.function("", "roster_session", |lua, ()| {
        lua.to_value(&json!({"mode":"free","latency":25}))
    })
    .unwrap();
    let messages = Rc::new(RefCell::new(Vec::<Json>::new()));
    let outputs = messages.clone();
    vm.function("", "SendNUIMessage", move |lua, msg: Value| {
        let msg: Json = lua.from_value(msg)?;
        assert!(serde_json::to_vec(&msg).unwrap().len() < 32 * 1024);
        outputs.borrow_mut().push(msg);
        Ok(true)
    })
    .unwrap();
    vm.load("client.luau", ROSTER).unwrap();
    assert!(vm.fire("tick", &[]).is_empty());
    assert!(!focused.get());
    assert!(messages.borrow().is_empty());
    busy.set(false);
    assert!(vm.fire("tick", &[]).is_empty());
    assert!(focused.get());
    {
        let list = messages.borrow();
        assert_eq!(list.len(), 10);
        assert_eq!(
            list[0],
            json!({"id":1,"type":"sixm-roster-start","total":500,"latency":25,"mode":"free"})
        );
        assert_eq!(
            list[1]["rows"][0],
            json!({"id":318,"name":"Player 318","self":true})
        );
        assert_eq!(
            list[8]["rows"].as_array().unwrap().last().unwrap()["id"],
            500
        );
        assert_eq!(list[9]["type"], "sixm-roster-commit");
    }
    vm.dispatch_nui("roster-close", &json!({}), |answer| {
        assert_eq!(answer.unwrap(), json!({"ok":true}))
    })
    .unwrap();
    assert!(!focused.get());
    assert_eq!(
        messages.borrow().last().unwrap()["type"],
        "sixm-roster-close"
    );
    pressed.set(false);
    pad.set(true);
    assert!(vm.fire("tick", &[]).is_empty());
    assert!(focused.get());
    focused.set(false);
    assert!(vm.fire("tick", &[]).is_empty());
    assert_eq!(
        messages.borrow().last().unwrap()["type"],
        "sixm-roster-close"
    );
}
