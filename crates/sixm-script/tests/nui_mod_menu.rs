use mlua::{LuaSerdeExt, Value};
use serde_json::{Value as Json, json};
use sixm_script::{Limits, Vm};
use std::{cell::RefCell, rc::Rc};

#[test]
fn starter_loads_and_dispatches_in_a_real_resource_vm() {
    let vm = Vm::new("nui_mod_menu", Limits::CLIENT, |_| {}).unwrap();
    let output = Rc::new(RefCell::new(Vec::<Json>::new()));
    let focus = Rc::new(RefCell::new(Vec::<bool>::new()));
    let messages = output.clone();
    vm.enable_nui_callbacks().unwrap();
    vm.function("", "SendNUIMessage", move |lua, v: Value| {
        messages.borrow_mut().push(lua.from_value(v)?);
        Ok(true)
    })
    .unwrap();
    let choices = focus.clone();
    vm.function(
        "",
        "SetNuiFocus",
        move |_, (keys, pointer): (bool, bool)| {
            assert_eq!(keys, pointer);
            choices.borrow_mut().push(keys);
            Ok(true)
        },
    )
    .unwrap();
    vm.function("", "SetNuiFocusKeepInput", |_, keep: bool| {
        assert!(!keep);
        Ok(true)
    })
    .unwrap();
    vm.load(
        "menu.luau",
        include_str!("../../../examples/nui_mod_menu/menu.luau"),
    )
    .unwrap();
    vm.load(
        "client.luau",
        include_str!("../../../examples/nui_mod_menu/client.luau"),
    )
    .unwrap();
    vm.command("modmenu", 0, &[], "modmenu").unwrap().unwrap();
    assert_eq!(*focus.borrow(), [true]);
    assert_eq!(output.borrow()[0]["rows"][0]["value"], true);
    let call = |v: Json| {
        let last = Rc::new(RefCell::new(None));
        let target = last.clone();
        vm.dispatch_nui("mod-menu-action", &v, move |data| {
            *target.borrow_mut() = Some(data.unwrap())
        })
        .unwrap();
        let reply = last.borrow_mut().take().unwrap();
        reply
    };
    assert_eq!(
        call(json!({"action":"select","id":"tips","revision":1,"value":"no"}))["ok"],
        false
    );
    assert_eq!(
        call(json!({"action":"select","id":"tips","revision":1,"value":false}))["ok"],
        true
    );
    assert_eq!(output.borrow().last().unwrap()["rows"][0]["value"], false);
    assert_eq!(
        call(json!({"action":"select","id":"density","revision":2,"value":"unsupported"}))["ok"],
        false
    );
    assert_eq!(
        call(json!({"action":"select","id":"density","revision":2,"value":"compact"}))["ok"],
        true
    );
    assert_eq!(
        call(json!({"action":"select","id":"help","revision":3}))["ok"],
        true
    );
    assert_eq!(output.borrow().last().unwrap()["page"], "Help and controls");
    assert_eq!(
        call(json!({"action":"select","id":"tips","revision":3,"value":true}))["ok"],
        false
    );
    assert_eq!(
        call(json!({"action":"select","id":"key","revision":4}))["ok"],
        true
    );
    assert_eq!(call(json!({"action":"back","revision":5}))["ok"], true);
    assert_eq!(
        output.borrow().last().unwrap()["page"],
        "Player preferences"
    );
    assert_eq!(call(json!({"action":"back","revision":6}))["ok"], true);
    assert_eq!(*focus.borrow(), [true, false]);
    assert_eq!(
        output.borrow().last().unwrap()["action"],
        "sixm-mod-menu:hide"
    );

    vm.command("modmenu", 0, &[], "modmenu").unwrap().unwrap();
    let rev = output.borrow().last().unwrap()["revision"]
        .as_u64()
        .unwrap();
    assert_eq!(
        call(json!({"action":"select","id":"scale","revision":rev,"value":104}))["ok"],
        false
    );
    assert_eq!(
        call(json!({"action":"select","id":"scale","revision":rev,"value":130}))["ok"],
        false
    );
    assert_eq!(
        call(json!({"action":"select","id":"controls","revision":rev}))["ok"],
        false
    );
    assert_eq!(
        call(json!({"action":"select","id":"scale","revision":rev,"value":105}))["ok"],
        true
    );
    assert_eq!(output.borrow().last().unwrap()["rows"][3]["value"], 105);
    assert_eq!(
        call(json!({"action":"select","id":"callsign","revision":rev+1,"value":"two\nlines"}))["ok"],
        false
    );
    assert_eq!(
        call(json!({"action":"select","id":"callsign","revision":rev+1,"value":"a".repeat(25)}))["ok"],
        false
    );
    assert_eq!(
        call(json!({"action":"select","id":"callsign","revision":rev+1,"value":"Troid"}))["ok"],
        true
    );
    assert_eq!(output.borrow().last().unwrap()["rows"][4]["value"], "Troid");
}
