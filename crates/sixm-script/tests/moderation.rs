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

/// The moderation script with `fixture` first: six players (1 and 6 are
/// admins; 5 is in another zone), what they're told and who is moved.
fn movers(script: &str) -> Vm {
    let vm = Vm::new("moderation", Limits::SERVER, |_| {}).unwrap();
    vm.load(
        "fixture",
        r#"
        clock, said, moved = 0, {}, {}
        people = {
            {id=1, name="Boss", zone=0, pos={x=0,y=0,z=0}},
            {id=2, name="Andy", zone=0, pos={x=50,y=0,z=0}},
            {id=3, name="Andrea", zone=0, pos={x=5,y=0,z=0}},
            {id=4, name="Tide", zone=0, pos={x=900,y=0,z=0}},
            {id=5, name="Racer", zone=3, pos={x=1,y=0,z=0}},
            {id=6, name="Other Admin", zone=0, pos={x=2,y=0,z=0}},
        }
        function now() return clock end
        function players() return people end
        function player(id) for _, p in people do if p.id == id then return p end end return nil end
        function is_admin(id) return id == 0 or id == 1 or id == 6 end
        function notice(_, text) table.insert(said, text) end
        function moderate(_, action, id, to)
            assert(action == "tp")
            table.insert(moved, id .. ">" .. to)
            return if id == 3 then "Request not sent." else "Moved."
        end
    "#,
    )
    .unwrap();
    vm.load("server.luau", script).unwrap();
    vm
}

/// `/move` (what `/tp <who> <to>` runs) from `src`: what they were told, and
/// who was moved where.
fn moving(vm: &Vm, src: u32, line: &str) -> (String, String) {
    vm.load("later", "clock += 2; said, moved = {}, {}")
        .unwrap();
    let args: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
    vm.command("move", src, &args, &format!("move {line}"))
        .unwrap()
        .unwrap();
    let said = vm.eval("return said[#said] or ''").unwrap();
    let moved = vm.eval("return table.concat(moved, ',')").unwrap();
    (
        said.as_str().unwrap().to_owned(),
        moved.as_str().unwrap().to_owned(),
    )
}

#[test]
fn admins_move_players_at_once_by_name_number_or_selector() {
    let vm = movers(SCRIPT);
    assert!(vm.command_info("move").unwrap().restricted);
    let m = |src, line| moving(&vm, src, line);
    assert_eq!(
        m(2, "Andy @s"),
        ("Only an admin can move other players.".into(), "".into())
    );
    assert_eq!(
        m(1, "Andy @s"),
        ("Moved 1 player to Boss.".into(), "2>1".into())
    );
    assert_eq!(m(1, "#4 andy").1, "4>2", "a number, and a name in any case");
    // Everyone else, never an admin; one couldn't be moved.
    let (said, moved) = m(1, "@a @s");
    assert_eq!(moved, "2>1,3>1,4>1");
    assert!(
        said.starts_with("Moved 2 players to Boss. 1 couldn't be"),
        "{said}"
    );
    assert_eq!(m(1, "@a Tide").1, "2>4,3>4", "not the one they go to");
    // @p is the nearest to the admin: the admin.
    assert_eq!(m(1, "Andy @p").1, "2>1");
    assert_eq!(
        m(1, "Andy @a"),
        ("Name one player to go to.".into(), "".into())
    );
    assert!(
        m(1, "And @s")
            .0
            .starts_with("More than one player's name starts with And")
    );
    assert_eq!(
        m(1, "Racer @s").0,
        "Nobody here is called Racer.",
        "only the main world"
    );
    assert!(m(1, "@x @s").0.starts_with("Use @s"));
    assert!(m(1, "Andy").0.starts_with("Use /tp <who> <to>"));
    // Once a second, however many it moves.
    vm.load("same time", "clock -= 2").unwrap();
    assert_eq!(
        m(1, "Andy @s"),
        (
            "Please wait a moment before trying again.".into(),
            "".into()
        )
    );
    // A server that turned it off.
    let off = movers(&SCRIPT.replace(r#"local moves = "admin""#, r#"local moves = "off""#));
    assert_eq!(
        moving(&off, 1, "Andy @s"),
        (
            "This server has turned off moving other players.".into(),
            "".into()
        )
    );
}
