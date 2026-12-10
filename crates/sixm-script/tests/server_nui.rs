use mlua::{LuaSerdeExt, Value};
use serde_json::{Value as Json, json};
use sixm_script::{Limits, Vm};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const PEDS: &str = include_str!("../../../apps/sixm-server/resources/peds/client.luau");
const MENU: &str = include_str!("../../../apps/sixm-server/resources/peds/menu.luau");
const CHAT: &str = include_str!("../../../apps/sixm-server/resources/chat/client.luau");

struct Harness {
    vm: Vm,
    key: Rc<RefCell<String>>,
    messages: Rc<RefCell<Vec<Json>>>,
    focus: Rc<Cell<bool>>,
    native: Rc<Cell<usize>>,
    calls: Rc<RefCell<Vec<String>>>,
}
impl Harness {
    fn new(ready: bool) -> Self {
        let vm = Vm::new("server-menu-test", Limits::CLIENT, |_| {}).unwrap();
        let key = Rc::new(RefCell::new(String::new()));
        let messages = Rc::new(RefCell::new(Vec::new()));
        let focus = Rc::new(Cell::new(false));
        let native = Rc::new(Cell::new(0));
        let calls = Rc::new(RefCell::new(Vec::new()));
        vm.enable_nui_callbacks().unwrap();
        let m = messages.clone();
        vm.function("", "SendNUIMessage", move |lua, v: Value| {
            m.borrow_mut().push(lua.from_value(v)?);
            Ok(true)
        })
        .unwrap();
        let f = focus.clone();
        vm.function("", "SetNuiFocus", move |_, (key, _): (bool, bool)| {
            f.set(key);
            Ok(true)
        })
        .unwrap();
        let f = focus.clone();
        vm.function("", "IsNuiFocused", move |_, (): ()| Ok(f.get()))
            .unwrap();
        vm.function("", "IsNuiReady", move |_, (): ()| Ok(ready))
            .unwrap();
        vm.function("", "SetNuiFocusKeepInput", |_, _: bool| Ok(true))
            .unwrap();
        let k = key.clone();
        vm.function("input", "pressed", move |_, v: String| Ok(*k.borrow() == v))
            .unwrap();
        vm.function("input", "capture", |_, _: bool| Ok(()))
            .unwrap();
        vm.function("input", "text", |_, _: bool| Ok(())).unwrap();
        vm.function("input", "typed", |_, (): ()| Ok(String::new()))
            .unwrap();
        let n = native.clone();
        vm.function("ui", "show", move |_, _: mlua::MultiValue| {
            n.set(n.get() + 1);
            Ok(true)
        })
        .unwrap();
        vm.function("ui", "hide", |_, _: String| Ok(())).unwrap();
        vm.function("ui", "notify", |_, _: mlua::MultiValue| Ok(()))
            .unwrap();
        vm.function("files", "read", |_, name: String| {
            Ok(match name.as_str() {
                "vehicles.txt" => "Street|Example Sedan|000000ff",
                "peds.txt" => "Sample|Example Ped|000000ab",
                _ => "",
            })
        })
        .unwrap();
        let c = calls.clone();
        vm.function("", "execute", move |_, x: String| {
            c.borrow_mut().push(x);
            Ok(())
        })
        .unwrap();
        let c = calls.clone();
        vm.function("net", "emit", move |_, (event, msg): (String, String)| {
            c.borrow_mut().push(format!("{event}:{msg}"));
            Ok(())
        })
        .unwrap();
        vm.function("skin", "set", |_, _: String| Ok(())).unwrap();
        vm.function("skin", "reset", |_, (): ()| Ok(())).unwrap();
        Self {
            vm,
            key,
            messages,
            focus,
            native,
            calls,
        }
    }
    fn tick(&self, key: &str) {
        *self.key.borrow_mut() = key.to_owned();
        let errors = self.vm.fire("tick", &[]);
        assert!(errors.is_empty(), "{errors:?}");
    }
    fn last(&self) -> Json {
        self.messages.borrow().last().unwrap().clone()
    }
    fn nui(&self, route: &str, data: Json) -> Json {
        let r = Rc::new(RefCell::new(None));
        let t = r.clone();
        self.vm
            .dispatch_nui(route, &data, move |x| *t.borrow_mut() = Some(x.unwrap()))
            .unwrap();
        let result = r.borrow_mut().take().unwrap();
        result
    }
}
#[test]
fn spawn_reuses_framework_and_preserves_classic_and_car_routes() {
    let h = Harness::new(true);
    h.vm.load("menu.luau", MENU).unwrap();
    h.vm.load("client.luau", PEDS).unwrap();
    h.tick("f3");
    assert!(h.focus.get());
    assert_eq!(h.last()["page"], "Spawn");
    let click = |h: &Harness, id: &str| {
        h.nui(
            "mod-menu-action",
            json!({"action":"select","id":id,"revision":h.last()["revision"]}),
        )
    };
    assert_eq!(click(&h, "entry-1")["ok"], true);
    assert_eq!(h.last()["page"], "Vehicles");
    assert_eq!(click(&h, "entry-1")["ok"], true);
    assert_eq!(h.last()["page"], "Street");
    let r = h.nui(
        "mod-menu-action",
        json!({"action":"back","revision":h.last()["revision"]}),
    );
    assert_eq!(r["ok"], true);
    assert_eq!(h.last()["page"], "Vehicles");
    click(&h, "entry-1");
    click(&h, "entry-1");
    assert_eq!(*h.calls.borrow(), ["car 000000ff"]);
    assert!(!h.focus.get());
    let h = Harness::new(false);
    h.vm.load("menu.luau", MENU).unwrap();
    h.vm.load("client.luau", PEDS).unwrap();
    h.tick("f3");
    assert!(!h.focus.get());
    assert!(h.native.get() > 0);
}
#[test]
fn chat_keeps_user_commands_server_messages_and_fallback() {
    let h = Harness::new(true);
    h.vm.load("client.luau", CHAT).unwrap();
    h.tick("t");
    assert_eq!(h.last()["open"], true);
    assert!(h.focus.get());
    assert_eq!(
        h.nui(
            "server-chat",
            json!({"action":"send","text":"line\\nline\n"})
        )["ok"],
        false
    );
    assert_eq!(
        h.nui("server-chat", json!({"action":"send","text":" hello "}))["ok"],
        true
    );
    assert_eq!(*h.calls.borrow(), ["chat:message:hello"]);
    assert!(!h.focus.get());
    h.tick("slash");
    assert_eq!(h.last()["initial"], "/");
    h.nui("server-chat", json!({"action":"send","text":"/players"}));
    assert_eq!(*h.calls.borrow(), ["chat:message:hello", "players"]);
    let failed = Harness::new(false);
    failed.vm.load("client.luau", CHAT).unwrap();
    failed.tick("t");
    assert!(failed.native.get() > 0);
    assert!(!failed.focus.get());
}

#[test]
fn car_registration_does_not_claim_client_creation_or_remove_the_previous_car_on_failure() {
    let vm = Vm::new("car-test", Limits::SERVER, |_| {}).unwrap();
    let now = Rc::new(Cell::new(5.0_f64));
    let time = now.clone();
    vm.function("", "now", move |_, (): ()| Ok(time.get()))
        .unwrap();
    let next = Rc::new(Cell::new(Some(10u32)));
    let spawn = next.clone();
    vm.function("", "spawn_car", move |_, (id, model): (u32, String)| {
        assert_eq!(id, 2);
        assert_eq!(model, "3d45e1e69ec09232");
        Ok(spawn.get())
    })
    .unwrap();
    let deleted = Rc::new(RefCell::new(Vec::new()));
    let removed = deleted.clone();
    vm.function("", "remove_object", move |_, id: u32| {
        removed.borrow_mut().push(id);
        Ok(true)
    })
    .unwrap();
    let notices = Rc::new(RefCell::new(Vec::<String>::new()));
    let out = notices.clone();
    vm.function(
        "net",
        "emit",
        move |_, (to, route, packet): (u32, String, mlua::Table)| {
            assert_eq!(to, 2);
            assert_eq!(route, "chat:add");
            out.borrow_mut().push(packet.get("text")?);
            Ok(())
        },
    )
    .unwrap();
    vm.load(
        "car",
        include_str!("../../../apps/sixm-server/resources/car/server.luau"),
    )
    .unwrap();
    let car = || vm.command("car", 2, &[], "car").unwrap().unwrap();
    car();
    assert!(
        notices
            .borrow()
            .last()
            .unwrap()
            .contains("Car #10 registered")
    );
    now.set(10.0);
    next.set(None);
    car();
    assert!(
        notices
            .borrow()
            .last()
            .unwrap()
            .contains("could not register")
    );
    assert!(deleted.borrow().is_empty());
    now.set(15.0);
    next.set(Some(11));
    car();
    assert_eq!(*deleted.borrow(), [10]);
    assert!(
        notices
            .borrow()
            .last()
            .unwrap()
            .contains("Car #11 registered")
    );
}
