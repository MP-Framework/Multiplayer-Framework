use serde_json::{Value as Json, json};
use sixm_script::{Limits, Vm};

const SERVER: &str = include_str!("../../../apps/sixm-server/resources/waypoint/server.luau");
const CLIENT: &str = include_str!("../../../apps/sixm-server/resources/waypoint/client.luau");

fn vm(limits: Limits, fixture: &str, script: &str) -> Vm {
    let vm = Vm::new("waypoint", limits, |_| {}).unwrap();
    vm.load("fixture", fixture).unwrap();
    vm.load("script", script).unwrap();
    vm
}

#[test]
fn invitations_need_consent_end_and_stay_in_one_zone() {
    let vm = vm(Limits::SERVER, r#"
        clock, sent, people = 0, {}, {}
        for i = 1, 3 do people[i] = {id=i, name="x", pos={}, zone=if i == 3 then 1 else 0} end
        function now() return clock end
        function player(id) return people[id] end
        function players() return people end
        function is_admin(id) return id == 1 end
        function notice() end
        function set_interval(_, f) every_second = f end
        function net.emit(...) table.insert(sent, {...}) end
    "#, SERVER);
    let ask = |clock: u32, from: u32, args: &[Json]| {
        vm.load("time", &format!("clock = {clock}")).unwrap();
        let errors = vm.fire_net("waypoint:ask", Some(from), args);
        assert!(errors.is_empty(), "{errors:?}");
    };
    let sent = || vm.eval("return #sent").unwrap();
    // Player 1 invites everyone: player 3 is in another zone.
    ask(0, 1, &[json!("share"), json!(0), json!(1), json!(1), json!(2), json!(3)]);
    assert_eq!(vm.eval("return {#sent, sent[1][1], sent[1][2]}").unwrap(), json!([1, 2, "waypoint:invite"]));
    // A wrong token, then the right one, then a second time.
    ask(1, 2, &[json!("go"), json!(99), json!(1)]);
    assert_eq!(sent(), json!(1));
    ask(3, 2, &[json!("go"), json!(1), json!(2)]);
    assert_eq!(vm.eval("return {#sent, sent[2][1], sent[2][2]}").unwrap(), json!([2, 2, "waypoint:ok"]));
    ask(5, 2, &[json!("go"), json!(1), json!(3)]);
    // Out of bounds.
    ask(7, 2, &[json!("travel"), json!(0), json!(4), json!(100000), json!(0), json!(1)]);
    assert_eq!(sent(), json!(2));
    // Not accepted for five minutes: it ends.
    ask(40, 1, &[json!("share"), json!(2), json!(5), json!(1), json!(2), json!(3)]);
    vm.load("late", "clock = 341; every_second()").unwrap();
    assert_eq!(vm.eval("return {#sent, sent[4][2]}").unwrap(), json!([4, "waypoint:end"]));
    // Taken back by the sender.
    ask(350, 1, &[json!("share"), json!(0), json!(6), json!(1), json!(2), json!(3)]);
    assert!(vm.fire_net("waypoint:off", Some(1), &[]).is_empty());
    assert_eq!(vm.eval("return {#sent, sent[6][2]}").unwrap(), json!([6, "waypoint:end"]));
}

#[test]
fn nobody_moves_without_asking_and_only_to_the_place_they_saw() {
    let vm = vm(Limits::CLIENT, r#"
        x, moves, page, asked = 5, 0, nil, {}
        function me() return {id=1, name="x"} end
        function roster_session() return {mode="free"} end
        function waypoint() return x, 2, 3 end
        ui = {notify=function() end, page=function(p) page = p end}
        teleport = {busy=function() return false end, to=function(a, _, _, ground) assert(ground); last = a; moves += 1 end}
        function net.emit(...) asked = {...} end
    "#, CLIENT);
    let moves = || vm.eval("return moves").unwrap();
    let tell = |event: &str, args: &[Json]| {
        let errors = vm.fire_net(event, None, args);
        assert!(errors.is_empty(), "{errors:?}");
    };
    assert!(vm.fire("resource_started", &[]).is_empty());
    assert_eq!(vm.eval("return #page.rows").unwrap(), json!(3));
    tell("waypoint:invite", &[json!(1), json!(2), json!("Ann"), json!(1), json!(2), json!(3)]);
    assert_eq!(vm.eval("return page.rows[1].label").unwrap(), json!("Meet #2 Ann"));
    tell("waypoint:ok", &[json!(1), json!(1), json!(1), json!(2), json!(3)]);
    assert_eq!(moves(), json!(0), "an answer to nothing");
    // The marker moves between asking and the answer.
    vm.command("tpwp", 0, &[], "").unwrap().unwrap();
    vm.load("moved", "x = 6").unwrap();
    tell("waypoint:ok", &[json!(1), json!(0), json!(5), json!(2), json!(3)]);
    assert_eq!(moves(), json!(0));
    // Accepted from F3, once.
    assert!(vm.fire("menu_select", &[json!("go")]).is_empty());
    assert_eq!(vm.eval("return asked[2]").unwrap(), json!("go"));
    for _ in 0..2 {
        tell("waypoint:ok", &[json!(2), json!(1), json!(1), json!(2), json!(3)]);
    }
    assert_eq!(moves(), json!(1));
    assert_eq!(vm.eval("return page.rows[1].id").unwrap(), json!("travel"), "the invitation is used");
}
