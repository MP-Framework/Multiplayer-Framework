use serde_json::{Value as Json, json};
use sixm_script::{Limits, Vm};

const SERVER: &str = include_str!("../../../apps/sixm-server/resources/race/server.luau");
const CLIENT: &str = include_str!("../../../apps/sixm-server/resources/race/client.luau");

const SERVER_FIXTURE: &str = r#"
    clock, sent, said, people, saved = 0, {}, {}, {}, {}
    for i = 1, 3 do people[i] = {id=i, name="P" .. i, pos={x=0, y=0, z=0}, zone=if i == 3 then 1 else 0} end
    function now() return clock end
    function player(id) return people[id] end
    function players() local out = {} for _, p in people do table.insert(out, p) end return out end
    function is_admin(id) return id == 0 end
    function notice(id, text) table.insert(said, {id, text}) end
    function set_interval(_, f) every = f end
    function net.emit(...) table.insert(sent, {...}) end
    store = {get=function(k) return saved[k] end, set=function(k, v) saved[k] = v end}
    function at(id, x, y) people[id].pos = {x=x, y=y, z=0} end
    function sent_named(name)
        local out = {}
        for _, s in sent do if s[2] == name then table.insert(out, s) end end
        return out
    end
"#;

fn server() -> Vm {
    let vm = Vm::new("race", Limits::SERVER, |_| {}).unwrap();
    vm.load("fixture", SERVER_FIXTURE).unwrap();
    vm.load("server.luau", SERVER).unwrap();
    vm
}

fn run(vm: &Vm, src: u32, line: &str) {
    let args: Vec<String> = line.split_whitespace().map(ToString::to_string).collect();
    vm.command("race", src, &args, line).unwrap().unwrap();
}

fn last_said(vm: &Vm, id: u32) -> String {
    let v = vm
        .eval(&format!(
            "for i = #said, 1, -1 do if said[i][1] == {id} then return said[i][2] end end return ''"
        ))
        .unwrap();
    v.as_str().unwrap().to_owned()
}

fn hit(vm: &Vm, src: u32, serial: u32, index: u32) {
    let errors = vm.fire_net("race:hit", Some(src), &[json!(serial), json!(index)]);
    assert!(errors.is_empty(), "{errors:?}");
}

fn tick(vm: &Vm, clock: f64) {
    vm.load("tick", &format!("clock = {clock}; every()"))
        .unwrap();
}

#[test]
fn a_race_runs_from_lobby_to_finish_order() {
    let vm = server();
    // Player 1 hosts and lays out a start line and two checkpoints.
    run(&vm, 1, "new");
    run(&vm, 1, "cp");
    run(&vm, 1, "cp");
    assert!(last_said(&vm, 1).contains("Too close"));
    vm.load("m", "at(1, 0, 100)").unwrap();
    run(&vm, 1, "cp");
    vm.load("m", "at(1, 0, 200)").unwrap();
    run(&vm, 1, "cp");
    assert_eq!(last_said(&vm, 1), "Checkpoint 2 added.");
    // Player 2 joins; player 3 is elsewhere in the world and can't.
    run(&vm, 2, "join");
    run(&vm, 3, "join");
    assert!(last_said(&vm, 3).contains("same part of the world"));
    // Each racer has the whole track and their own grid spot, side by side
    // behind the start line, facing up the track.
    let grids = vm.eval("local g = {} for _, s in sent_named('race:track') do g[s[1]] = s[6] end return {g[1], g[2]}").unwrap();
    assert_eq!(grids, json!([[-3.5, -6, 0], [3.5, -6, 0]]));
    // Only the host starts it.
    run(&vm, 2, "start");
    assert!(last_said(&vm, 2).contains("Only the race's host"));
    run(&vm, 1, "start 2");
    assert!(last_said(&vm, 1).contains("3 to 15"));
    run(&vm, 1, "start 3");
    assert_eq!(
        vm.eval("local c = sent_named('race:countdown') return {#c, c[1][4], c[2][4]}")
            .unwrap(),
        json!([2, 3000, 3000])
    );
    run(&vm, 3, "join");
    assert!(last_said(&vm, 3).contains("started"));
    // Too early: nothing counts.
    vm.load("m", "at(1, 0, 100); at(2, 0, 100)").unwrap();
    hit(&vm, 1, 1, 2);
    assert_eq!(
        vm.eval("return #sent_named('race:progress')").unwrap(),
        json!(0)
    );
    tick(&vm, 3.0);
    assert!(last_said(&vm, 1).contains("Go!"));
    // A claim from far away, or out of order, is put right.
    vm.load("m", "at(2, 0, 400)").unwrap();
    hit(&vm, 2, 1, 2);
    hit(&vm, 2, 1, 3);
    assert_eq!(
        vm.eval("local p = sent_named('race:progress') return {#p, p[1][4], p[1][5], p[2][4]}")
            .unwrap(),
        json!([2, 2, false, 2])
    );
    // Player 1 goes through both checkpoints and wins.
    tick(&vm, 10.0);
    hit(&vm, 1, 1, 2);
    vm.load("m", "at(1, 5, 205)").unwrap();
    tick(&vm, 64.25);
    hit(&vm, 1, 1, 3);
    let won = vm
        .eval("local f = sent_named('race:finish') return {#f, f[1][4], f[1][6], f[1][7]}")
        .unwrap();
    assert_eq!(won, json!([2, 1, 1, 61250]));
    assert_eq!(last_said(&vm, 2), "P1 finished 1st in 1:01.2.");
    // Standings put the winner first, player 2 second with no checkpoints.
    tick(&vm, 64.5);
    tick(&vm, 64.75);
    tick(&vm, 65.0);
    tick(&vm, 65.25);
    let rows = vm.eval("local s = sent_named('race:standings') local r = s[#s][5] return {r[1].id, r[1].done, r[2].id, r[2].cp}").unwrap();
    assert_eq!(rows, json!([1, true, 2, 0]));
    // Player 2 follows and the race is over.
    vm.load("m", "at(2, 0, 100)").unwrap();
    hit(&vm, 2, 1, 2);
    vm.load("m", "at(2, 0, 200)").unwrap();
    tick(&vm, 70.0);
    hit(&vm, 2, 1, 3);
    assert_eq!(
        vm.eval("local f = sent_named('race:finish') return {#f, f[4][4], f[4][6]}")
            .unwrap(),
        json!([4, 2, 2])
    );
    assert!(last_said(&vm, 1).starts_with("Race results: 1st P1 1:01.2, 2nd P2 1:07.0"));
    assert_eq!(vm.eval("return #sent_named('race:end')").unwrap(), json!(2));
    run(&vm, 1, "status");
    assert!(last_said(&vm, 1).contains("No race is open"));
}

#[test]
fn the_host_leaving_the_lobby_calls_it_off_and_tracks_are_kept() {
    let vm = server();
    run(&vm, 1, "new");
    run(&vm, 1, "cp 0 0 0");
    run(&vm, 1, "cp 0 300 0");
    run(&vm, 1, "save Airport-1");
    assert!(last_said(&vm, 1).contains("Saved track airport-1"));
    run(&vm, 2, "join");
    run(&vm, 2, "new");
    assert!(last_said(&vm, 2).contains("P1 is hosting"));
    assert!(
        vm.fire("player_left", &[json!({"id": 1, "name": "P1"})])
            .is_empty()
    );
    let ended = vm
        .eval("local e = sent_named('race:end') return {e[#e][1], e[#e][4]}")
        .unwrap();
    assert_eq!(ended, json!([2, "The host left, so the race is off."]));
    // A new host loads the saved track.
    run(&vm, 2, "new");
    run(&vm, 2, "tracks");
    assert_eq!(last_said(&vm, 2), "Tracks: airport-1");
    run(&vm, 2, "load airport-1");
    assert!(last_said(&vm, 2).contains("1 checkpoints"));
    let track = vm
        .eval("local t = sent_named('race:track') return t[#t][4]")
        .unwrap();
    assert_eq!(track, json!([[0, 0, 0], [0, 300, 0]]));
    // The console can only look and end it.
    run(&vm, 0, "new");
    run(&vm, 0, "end");
    run(&vm, 2, "status");
    assert!(last_said(&vm, 2).contains("No race is open"));
}

#[test]
fn a_racer_who_changes_zone_is_out() {
    let vm = server();
    run(&vm, 1, "new");
    run(&vm, 2, "join");
    vm.load("m", "people[2].zone = 1").unwrap();
    tick(&vm, 1.0);
    let ended = vm
        .eval("local e = sent_named('race:end') return {#e, e[1][1], e[1][4]}")
        .unwrap();
    assert_eq!(
        ended,
        json!([1, 2, "You left the race's part of the world."])
    );
}

const CLIENT_FIXTURE: &str = r#"
    clock, notes, marks, emitted, hud = 0, {}, {}, {}, nil
    pos = {x=0, y=0, z=0}
    function now() return clock end
    function me() return {id=1, name="P1"} end
    function player(id) return {id=id, name="P1", pos=pos} end
    function roster_session() return {mode="free", latency=100} end
    ui = {notify=function(t) table.insert(notes, t) end, show=function(_, _, rows) hud = rows end, hide=function() hud = nil end}
    function net.emit(...) table.insert(emitted, {...}) end
"#;

fn client(with_engine: bool) -> Vm {
    let vm = Vm::new("race", Limits::CLIENT, |_| {}).unwrap();
    vm.load("fixture", CLIENT_FIXTURE).unwrap();
    if with_engine {
        vm.load(
            "engine",
            "race = {marks=function(l) table.insert(marks, l) return true end}",
        )
        .unwrap();
    }
    vm.load("client.luau", CLIENT).unwrap();
    vm
}

fn tell(vm: &Vm, event: &str, args: &[Json]) {
    let errors = vm.fire_net(event, None, args);
    assert!(errors.is_empty(), "{errors:?}");
}

fn frame(vm: &Vm, clock: f64) {
    vm.load("t", &format!("clock = {clock}")).unwrap();
    let errors = vm.fire("tick", &[]);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn the_client_counts_down_marks_checkpoints_and_claims_them() {
    let vm = client(true);
    let track = json!([[0, 0, 0], [0, 100, 0], [0, 200, 0]]);
    tell(
        &vm,
        "race:track",
        &[
            json!(1),
            track,
            json!(12),
            json!([-3.5, -6, 0]),
            json!("P1"),
        ],
    );
    // Before the start: the grid spot and the first checkpoint.
    let kinds = "local l = marks[#marks] local k = {} for i, m in l do k[i] = m.kind end return k";
    assert_eq!(vm.eval(kinds).unwrap(), json!(["grid", "next"]));
    // Counting down: the server started half a round trip (50 ms) earlier.
    tell(&vm, "race:countdown", &[json!(1), json!(3000)]);
    frame(&vm, 0.0);
    frame(&vm, 1.0);
    frame(&vm, 2.0);
    assert_eq!(
        vm.eval("return notes").unwrap(),
        json!(["You are in P1's race.", "3", "2", "1"])
    );
    frame(&vm, 2.96);
    assert_eq!(vm.eval("return notes[#notes]").unwrap(), json!("GO!"));
    // The finish is the one after: on the map, not yet a beam.
    assert_eq!(vm.eval(kinds).unwrap(), json!(["next", "after"]));
    // Through the first checkpoint: claimed once, and the marks move on.
    vm.load("p", "pos = {x=3, y=95, z=1}").unwrap();
    frame(&vm, 10.0);
    frame(&vm, 10.1);
    assert_eq!(
        vm.eval("return emitted").unwrap(),
        json!([["race:hit", 1, 2]])
    );
    assert_eq!(vm.eval(kinds).unwrap(), json!(["finish"]));
    // A late acknowledgement changes nothing; a refusal puts us back.
    tell(&vm, "race:progress", &[json!(1), json!(3), json!(true)]);
    assert_eq!(vm.eval(kinds).unwrap(), json!(["finish"]));
    tell(&vm, "race:progress", &[json!(1), json!(2), json!(false)]);
    assert_eq!(vm.eval(kinds).unwrap(), json!(["next", "after"]));
    frame(&vm, 10.2);
    assert_eq!(vm.eval("return #emitted").unwrap(), json!(2));
    // The server says we finished: no marks left, the result in the HUD.
    tell(
        &vm,
        "race:finish",
        &[json!(1), json!(1), json!("P1"), json!(1), json!(61250)],
    );
    assert_eq!(vm.eval("return #marks[#marks]").unwrap(), json!(0));
    assert_eq!(
        vm.eval("return notes[#notes]").unwrap(),
        json!("You finished 1st in 1:01.2!")
    );
    frame(&vm, 11.0);
    assert_eq!(
        vm.eval("return hud[2].spans[2][2]").unwrap(),
        json!("1st 1:01.2")
    );
    // Another race's end is not ours; ours clears everything.
    tell(&vm, "race:end", &[json!(9), json!("x")]);
    assert!(vm.eval("return hud ~= nil").unwrap().as_bool().unwrap());
    tell(
        &vm,
        "race:end",
        &[json!(1), json!("Everyone has finished.")],
    );
    assert_eq!(
        vm.eval("return {hud == nil, notes[#notes]}").unwrap(),
        json!([true, "Everyone has finished."])
    );
}

#[test]
fn an_older_client_races_without_map_marks() {
    let vm = client(false);
    tell(
        &vm,
        "race:track",
        &[
            json!(1),
            json!([[0, 0, 0], [0, 100, 0]]),
            json!(12),
            json!(false),
            json!("P1"),
        ],
    );
    tell(&vm, "race:countdown", &[json!(1), json!(3000)]);
    frame(&vm, 3.0);
    frame(&vm, 4.0);
    assert_eq!(
        vm.eval("return {hud[3].spans[2][2], hud[4].spans[2][2]}").unwrap(),
        json!(["0/1", "100 m"])
    );
    vm.load("p", "pos = {x=0, y=100, z=0}").unwrap();
    frame(&vm, 5.0);
    frame(&vm, 5.5);
    // Through it: one of one, counted at once.
    assert_eq!(vm.eval("return hud[3].spans[2][2]").unwrap(), json!("1/1"));
    assert_eq!(
        vm.eval("return emitted").unwrap(),
        json!([["race:hit", 1, 2]])
    );
}
