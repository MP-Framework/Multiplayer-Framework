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

#[test]
fn roster_mutes_only_where_there_is_voice() {
    let vm = Vm::new("roster-mute", Limits::CLIENT, |_| {}).unwrap();
    vm.enable_nui_callbacks().unwrap();
    vm.function("", "IsNuiReady", |_, ()| Ok(true)).unwrap();
    vm.function("", "SetNuiFocusKeepInput", |_, _: bool| Ok(true)).unwrap();
    vm.function("", "SetNuiFocus", |_, _: (bool, bool)| Ok(true)).unwrap();
    vm.function("", "IsNuiFocused", |_, ()| Ok(true)).unwrap();
    vm.function("input", "action_pressed", |_, _: String| Ok(false)).unwrap();
    vm.function("", "me", |lua, ()| lua.to_value(&json!({"id":1}))).unwrap();
    vm.function("", "players", |lua, ()| {
        lua.to_value(&json!([{"id":1,"name":"One"},{"id":2,"name":"Two"},{"id":3,"name":"Three"}]))
    })
    .unwrap();
    // `None`: this server runs no voice.
    let mutes = Rc::new(RefCell::new(None::<Vec<u32>>));
    let m = mutes.clone();
    vm.function("voice", "mutes", move |_, ()| Ok(m.borrow().clone())).unwrap();
    let m = mutes.clone();
    vm.function("voice", "mute", move |_, (id, mute): (u32, bool)| {
        let mut m = m.borrow_mut();
        let list = m.as_mut().unwrap();
        list.retain(|x| *x != id);
        if mute {
            list.push(id);
        }
        Ok(true)
    })
    .unwrap();
    let messages = Rc::new(RefCell::new(Vec::<Json>::new()));
    let outputs = messages.clone();
    vm.function("", "SendNUIMessage", move |lua, msg: Value| {
        outputs.borrow_mut().push(lua.from_value(msg)?);
        Ok(true)
    })
    .unwrap();
    vm.load("client.luau", ROSTER).unwrap();
    let ask = |body: Json| {
        let ok = Rc::new(Cell::new(false));
        let answered = ok.clone();
        vm.dispatch_nui("roster-mute", &body, move |a| answered.set(a.unwrap()["ok"] == true)).unwrap();
        ok.get()
    };
    // The last list sent: whether it has voice, and who is muted in it.
    let shown = || {
        let list = messages.borrow();
        let start = list.iter().rposition(|m| m["type"] == "sixm-roster-start").unwrap();
        let muted: Vec<u64> = list[start + 1]["rows"].as_array().unwrap().iter()
            .filter(|r| r["muted"] == true).map(|r| r["id"].as_u64().unwrap()).collect();
        (list[start]["voice"] == true, muted)
    };
    assert!(vm.command("roster", 1, &[], "roster").unwrap().is_ok());
    assert_eq!(shown(), (false, vec![]));
    assert!(!ask(json!({"id":2,"muted":true})), "no voice, nothing to mute");

    *mutes.borrow_mut() = Some(vec![3]);
    assert!(ask(json!({"id":2,"muted":true})));
    assert_eq!(shown(), (true, vec![2, 3]));
    assert!(ask(json!({"id":3,"muted":false})));
    assert_eq!(shown(), (true, vec![2]));
    for bad in [json!({"id":"2","muted":true}), json!({"id":2.5,"muted":true}), json!({"id":0,"muted":true}), json!({"id":2}), json!({})] {
        assert!(!ask(bad.clone()), "{bad}");
    }
    assert_eq!(*mutes.borrow(), Some(vec![2]));
}
