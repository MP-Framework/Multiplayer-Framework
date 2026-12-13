use serde_json::json;
use sixm_script::{Limits, Vm};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const SCRIPT: &str = include_str!("../../../apps/sixm-server/resources/moderation/server.luau");

#[test]
fn announcement_policy() {
    let vm = Vm::new("moderation", Limits::SERVER, |_| {}).unwrap();
    let now = Rc::new(Cell::new(0.0_f64));
    let clock = now.clone();
    vm.function("", "now", move |_, ()| Ok(clock.get())).unwrap();
    let granted = Rc::new(Cell::new(false));
    let role = granted.clone();
    vm.function("", "is_admin", move |_, id: u32| Ok(id == 0 || (id == 7 && role.get()))).unwrap();
    vm.function("", "notice", |_, _: (u32, String)| Ok(())).unwrap();
    let sent = Rc::new(RefCell::new(Vec::<String>::new()));
    let lines = sent.clone();
    vm.function("net", "emit", move |_, (to, event, line): (i64, String, mlua::Table)| {
        assert_eq!((to, event.as_str()), (-1, "chat:add"));
        assert_eq!(line.raw_get::<String>("kind")?, "server");
        lines.borrow_mut().push(line.raw_get("text")?);
        Ok(())
    })
    .unwrap();
    vm.load("server.luau", SCRIPT).unwrap();
    assert!(vm.command_info("announce").unwrap().restricted);
    let send = |id, text: &str| {
        let args: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
        vm.command("announce", id, &args, &format!("announce {text}")).unwrap().unwrap();
    };
    send(7, "not granted");
    granted.set(true);
    send(7, "");
    send(7, "bad\u{7}control");
    send(7, &"é".repeat(161));
    assert!(sent.borrow().is_empty());
    send(7, "first notice");
    send(7, "too soon");
    send(0, "console");
    assert_eq!(&*sent.borrow(), &["An admin: first notice", "An admin: console"]);
    now.set(5.0);
    send(7, &"é".repeat(160));
    assert_eq!(sent.borrow().len(), 3);
    assert!(vm.fire("player_left", &[json!({"id": 7})]).is_empty());
    send(7, "new session");
    assert_eq!(sent.borrow().len(), 4);
    granted.set(false);
    now.set(10.0);
    send(7, "revoked");
    assert_eq!(sent.borrow().len(), 4);
}

#[test]
fn moderation_checks_source_and_input() {
    let vm = Vm::new("moderation", Limits::SERVER, |_| {}).unwrap();
    vm.function("", "is_admin", |_, id: u32| Ok(id == 0 || id == 7)).unwrap();
    vm.function("", "notice", |_, _: (u32, String)| Ok(())).unwrap();
    vm.function("", "now", |_, ()| Ok(1)).unwrap();
    let calls = Rc::new(Cell::new(0));
    let seen = calls.clone();
    vm.function("", "moderate", move |_, (src, kind, id, text): (u32, String, u32, String)| {
        let expected = if seen.get() == 0 { (7,"kick",3,"test") } else { (3,"acceptbring",7,"42") };
        assert_eq!((src, kind.as_str(), id, text.as_str()), expected);
        seen.set(seen.get() + 1);
        Ok("OK")
    }).unwrap();
    vm.load("server.luau", SCRIPT).unwrap();
    assert!(vm.command_info("kick").unwrap().restricted);
    for (id, target) in [(9, "#3"), (7, "3"), (7, "#0"), (7, "#3"), (7, "#3")] {
        vm.command("kick", id, &[target.into(), "test".into()], "kick").unwrap().unwrap();
    }
    assert_eq!(calls.get(), 1);
    for cmd in ["bring","goto"] {
        assert!(vm.command_info(cmd).unwrap().restricted);
        vm.command(cmd,3,&["#7".into()],cmd).unwrap().unwrap();
    }
    assert!(!vm.command_info("acceptbring").unwrap().restricted);
    for src in [0,3,3] {
        vm.command("acceptbring",src,&["#7".into(),"42".into()],"acceptbring").unwrap().unwrap();
    }
    assert_eq!(calls.get(),2);
}
