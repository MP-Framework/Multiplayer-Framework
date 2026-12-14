use serde_json::{Value as Json, json};
use sixm_script::{Limits, Vm};

const SERVER: &str = include_str!("../../../apps/sixm-server/resources/race/server.luau");
const CLIENT: &str = include_str!("../../../apps/sixm-server/resources/race/client.luau");

const SERVER_FIXTURE: &str = r#"
    clock, sent, said, people, saved, zones, cars, removed = 0, {}, {}, {}, {}, {}, {}, {}
    for i = 1, 3 do people[i] = {id=i, name="P" .. i, key="k" .. i, pos={x=0, y=0, z=0}, zone=if i == 3 then 1 else 0} end
    function now() return clock end
    function player(id) return people[id] end
    function players() local out = {} for _, p in people do table.insert(out, p) end return out end
    -- P1 is an admin.
    function is_admin(id) return id == 0 or id == 1 end
    function notice(id, text) table.insert(said, {id, text}) end
    function set_interval(_, f) every = f end
    function net.emit(...) table.insert(sent, {...}) end
    function set_zone(id, zone) table.insert(zones, {id, zone}) people[id].zone = zone return true end
    function spawn_car(id, model, o) table.insert(cars, {id, model, o.handoff, o.at, o.heading}) return 100 + id end
    function remove_held_car(id) table.insert(removed, id) return true end
    store = {get=function(k) return saved[k] end, set=function(k, v) saved[k] = v end}
    function at(id, x, y) people[id].pos = {x=x, y=y, z=0} end
    function sent_named(name)
        local out = {}
        for _, s in sent do if s[2] == name then table.insert(out, s) end end
        return out
    end
    function chat()
        local out = {}
        for _, s in sent do if s[2] == "chat:add" then table.insert(out, s[3].text) end end
        return out
    end
"#;

const ZONE: u64 = 0x5243_0000;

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

fn open(vm: &Vm, src: u32, name: &str) {
    let errors = vm.fire_net("race:open", Some(src), &[json!(name)]);
    assert!(errors.is_empty(), "{errors:?}");
}

fn tick(vm: &Vm, clock: f64) {
    vm.load("tick", &format!("clock = {clock}; every()"))
        .unwrap();
}

/// P1 (an admin) defines the "airport" race: a start line and two checkpoints.
fn define(vm: &Vm) {
    run(vm, 1, "new airport");
    run(vm, 1, "cp 0 0 0");
    run(vm, 1, "cp 0 100 0");
    run(vm, 1, "cp 0 200 0");
    run(vm, 1, "car 0xABC123");
    run(vm, 1, "time 21:30");
    run(vm, 1, "weather rain");
    run(vm, 1, "save");
}

#[test]
fn rejoining_a_lobby_keeps_one_entry_per_racer() {
    let vm = server();
    define(&vm);
    open(&vm, 2, "airport");
    run(&vm, 3, "join");
    run(&vm, 3, "leave");
    run(&vm, 3, "join");
    run(&vm, 2, "start");
    assert_eq!(vm.eval("return #sent_named('race:countdown')").unwrap(), json!(2));
    run(&vm, 2, "end");
    assert_eq!(vm.eval("return removed").unwrap(), json!([3, 2, 3]));
}

#[test]
fn only_admins_define_races_and_they_are_kept() {
    let vm = server();
    run(&vm, 2, "new airport");
    assert_eq!(last_said(&vm, 2), "Only admins can define races.");
    run(&vm, 1, "new airport");
    run(&vm, 1, "cp");
    run(&vm, 1, "cp");
    assert!(last_said(&vm, 1).contains("Too close"));
    run(&vm, 1, "save");
    assert!(last_said(&vm, 1).contains("at least one checkpoint"));
    run(&vm, 1, "time 25:00");
    assert!(last_said(&vm, 1).contains("hh:mm"));
    run(&vm, 1, "weather snow");
    assert!(last_said(&vm, 1).starts_with("Weathers: sunny"));
    run(&vm, 1, "cp 0 100 0");
    run(&vm, 1, "cp 0 200 0");
    run(&vm, 1, "car 0xABC123");
    run(&vm, 1, "time 21:30");
    run(&vm, 1, "weather rain");
    run(&vm, 1, "save");
    assert_eq!(last_said(&vm, 1), "Saved airport: 2 checkpoints, car abc123, 21:30, rain. Its start is on everyone's map.");
    assert_eq!(
        vm.eval("return saved.races.airport").unwrap(),
        json!({"points": [[0, 0, 0], [0, 100, 0], [0, 200, 0]], "car": "abc123", "hour": 21, "minute": 30, "weather": "rain"})
    );
    // Everyone is told where it starts, and nothing is open.
    assert_eq!(
        vm.eval("local s = sent_named('race:starts') return {s[#s][1], s[#s][3], s[#s][4]}").unwrap(),
        json!([-1, [{"name": "airport", "x": 0, "y": 0, "z": 0}], false])
    );
    // A track saved by the first version is a race too, with the defaults.
    vm.load("old", "saved.tracks = {docks = {{0, 500, 0}, {0, 700, 0}}}").unwrap();
    run(&vm, 2, "list");
    assert_eq!(last_said(&vm, 2), "Races: airport, docks. Go to one's start on the map to open it.");
    run(&vm, 1, "edit docks");
    assert_eq!(last_said(&vm, 1), "Editing docks: 1 checkpoints, car 3d45e1e69ec09232, 12:00, clear. /race save when done.");
    // A client that asks is told them.
    assert!(vm.fire_net("race:ask", Some(3), &[]).is_empty());
    assert_eq!(vm.eval("local s = sent_named('race:starts') return {s[#s][1], #s[#s][3]}").unwrap(), json!([3, 2]));
    // A player joining later is told the starts.
    assert!(vm.fire("player_joined", &[json!({"id": 2, "name": "P2", "key": "k2"})]).is_empty());
    assert_eq!(
        vm.eval("local s = sent_named('race:starts') return {s[#s][1], #s[#s][3]}").unwrap(),
        json!([2, 2])
    );
    run(&vm, 2, "delete airport");
    assert_eq!(last_said(&vm, 2), "Only admins can define races.");
    run(&vm, 1, "delete airport");
    assert_eq!(vm.eval("return saved.races.airport == nil").unwrap(), json!(true));
}

#[test]
fn a_race_opened_at_its_start_runs_in_its_own_world() {
    let vm = server();
    define(&vm);
    // Too far from the start: nothing opens.
    vm.load("m", "at(2, 0, 300)").unwrap();
    open(&vm, 2, "airport");
    assert_eq!(last_said(&vm, 2), "Go to the race's start to open it.");
    // P2 at the start opens it: the chat tells everyone, P2 is in the race's world.
    vm.load("m", "at(2, 3, 2)").unwrap();
    open(&vm, 2, "airport");
    assert_eq!(
        vm.eval("return chat()").unwrap(),
        json!(["P2 is starting the airport race! Type /race join in the next 60 seconds to take part."])
    );
    assert_eq!(vm.eval("return zones").unwrap(), json!([[2, ZONE + 1]]));
    let track = vm.eval("local t = sent_named('race:track') return {t[1][1], t[1][6], t[1][7], t[1][8]}").unwrap();
    assert_eq!(
        track,
        json!([2, [0, -6, 0], "airport", {"hour": 21, "minute": 30, "weather": "rain", "traffic": false}])
    );
    assert_eq!(vm.eval("local s = sent_named('race:starts') return s[#s][4]").unwrap(), json!("airport"));
    // P3 is in another part of the world and joins by command: the same grid spot.
    run(&vm, 3, "join");
    assert_eq!(vm.eval("return zones[2]").unwrap(), json!([3, ZONE + 1]));
    // A car each, once at the grid spot, facing up the track, and each
    // racer told which is theirs.
    vm.load("m", "at(2, -3, -6); at(3, 50, 50)").unwrap();
    tick(&vm, 1.0);
    assert_eq!(
        vm.eval("return cars").unwrap(),
        json!([[2, "abc123", true, [0, -6, 0], 0]])
    );
    assert_eq!(vm.eval("return sent_named('race:car')").unwrap(), json!([[2, "race:car", 1, 102]]));
    vm.load("m", "at(3, 3, -6)").unwrap();
    tick(&vm, 1.25);
    tick(&vm, 2.5);
    // Both made on the one spot (they are ghosts to each other at the start).
    assert_eq!(vm.eval("return {#cars, cars[2][4]}").unwrap(), json!([2, [0, -6, 0]]));
    assert_eq!(vm.eval("local c = sent_named('race:car') return c[#c]").unwrap(), json!([3, "race:car", 1, 103]));
    // A reminder, then the count by itself after the wait.
    tick(&vm, 46.0);
    assert_eq!(
        vm.eval("local c = chat() return c[#c]").unwrap(),
        json!("The airport race starts in 15 seconds. /race join to take part.")
    );
    tick(&vm, 60.0);
    assert_eq!(vm.eval("return #sent_named('race:countdown')").unwrap(), json!(2));
    run(&vm, 1, "join");
    assert!(last_said(&vm, 1).contains("has started"));
    tick(&vm, 65.0);
    assert_eq!(last_said(&vm, 2), "Go!");
    // P2 drives through both checkpoints and wins; P3 never moves.
    vm.load("m", "at(2, 0, 100)").unwrap();
    hit(&vm, 2, 1, 2);
    vm.load("m", "at(2, 0, 200)").unwrap();
    tick(&vm, 125.0);
    hit(&vm, 2, 1, 3);
    assert_eq!(last_said(&vm, 3), "P2 finished 1st in 1:00.0.");
    // P3 leaves: back in their own part of the world, the race's car gone.
    // That leaves only P2, who has finished, so the race is over too.
    run(&vm, 3, "leave");
    assert_eq!(
        vm.eval("return {zones[#zones - 1], removed}").unwrap(),
        json!([[3, 1], [3, 2]])
    );
    // Everyone is out, so it ends: results in the chat, P2 sent home too.
    assert_eq!(
        vm.eval("local c = chat() return c[#c]").unwrap(),
        json!("airport race results: 1st P2 1:00.0")
    );
    assert_eq!(vm.eval("return zones[#zones]").unwrap(), json!([2, 0]));
    run(&vm, 2, "status");
    assert!(last_said(&vm, 2).contains("No race is on"));
}

#[test]
fn one_race_at_a_time_and_a_racer_who_drops_comes_back_home() {
    let vm = server();
    define(&vm);
    open(&vm, 1, "airport");
    run(&vm, 1, "new docks");
    run(&vm, 1, "cp 0 500 0");
    run(&vm, 1, "cp 0 700 0");
    run(&vm, 1, "save");
    vm.load("m", "at(2, 0, 500)").unwrap();
    open(&vm, 2, "docks");
    assert_eq!(last_said(&vm, 2), "The airport race is on. Wait for it to end.");
    // At the open race's start, E joins it.
    vm.load("m", "at(2, 0, 0)").unwrap();
    open(&vm, 2, "airport");
    assert!(last_said(&vm, 1).contains("P2 joined"));
    // Only the opener (or an admin) starts early.
    run(&vm, 2, "start");
    assert!(last_said(&vm, 2).contains("Only whoever opened"));
    run(&vm, 1, "start");
    assert_eq!(vm.eval("return #sent_named('race:countdown')").unwrap(), json!(2));
    // P2 drops off the server mid-race; back on, they are in the shared world.
    vm.load("m", "people[2] = nil").unwrap();
    assert!(vm.fire("player_left", &[json!({"id": 2, "name": "P2", "key": "k2"})]).is_empty());
    vm.load("m", "people[2] = {id=2, name='P2', key='k2', pos={x=0, y=0, z=0}, zone=0x52430001}").unwrap();
    assert!(vm.fire("player_joined", &[json!({"id": 2, "name": "P2", "key": "k2"})]).is_empty());
    assert_eq!(vm.eval("return zones[#zones]").unwrap(), json!([2, 0]));
    // A racer moved out of the race's world is out of the race.
    vm.load("m", "people[1].zone = 0").unwrap();
    tick(&vm, 1.0);
    let ended = vm
        .eval("local e = sent_named('race:end') return {e[#e][1], e[#e][4]}")
        .unwrap();
    assert_eq!(ended, json!([1, "You left the race's part of the world."]));
}

#[test]
fn an_admin_adds_points_where_they_are_with_a_key() {
    let vm = server();
    let draft = "local s = sent_named('race:draft') local l = s[#s] return {l[1], l[3], l[4], l[5]}";
    run(&vm, 1, "new docks");
    assert_eq!(vm.eval(draft).unwrap(), json!([1, "docks", 0, false]));
    // E (race:cp): a point where the server has them, the start line first.
    vm.load("p", "at(1, 0, 500)").unwrap();
    assert!(vm.fire_net("race:cp", Some(1), &[]).is_empty());
    assert!(last_said(&vm, 1).starts_with("Start line set."));
    assert_eq!(vm.eval(draft).unwrap(), json!([1, "docks", 0, true]));
    // Too close is refused as with /race cp; further on, a checkpoint.
    assert!(vm.fire_net("race:cp", Some(1), &[]).is_empty());
    assert!(last_said(&vm, 1).contains("Too close"));
    vm.load("p", "at(1, 0, 600)").unwrap();
    assert!(vm.fire_net("race:cp", Some(1), &[]).is_empty());
    assert_eq!(last_said(&vm, 1), "Checkpoint 1 added.");
    assert_eq!(vm.eval(draft).unwrap(), json!([1, "docks", 1, true]));
    // Not someone else's, nor anyone's not defining a race.
    vm.load("p", "at(2, 0, 900)").unwrap();
    assert!(vm.fire_net("race:cp", Some(2), &[]).is_empty());
    // Saved: done defining, and the button adds nothing more.
    run(&vm, 1, "save");
    assert_eq!(vm.eval("local s = sent_named('race:draft') return {#s[#s], s[#s][1]}").unwrap(), json!([2, 1]));
    vm.load("p", "at(1, 0, 800)").unwrap();
    assert!(vm.fire_net("race:cp", Some(1), &[]).is_empty());
    assert_eq!(
        vm.eval("return saved.races.docks.points").unwrap(),
        json!([[0, 500, 0], [0, 600, 0]])
    );
    run(&vm, 1, "cp");
    assert!(last_said(&vm, 1).starts_with("Start with /race new"));
}

#[test]
fn racers_are_sent_back_for_teleports_and_for_leaving_the_race_car() {
    let vm = server();
    define(&vm);
    vm.load("m", "at(2, 3, 2)").unwrap();
    open(&vm, 2, "airport");
    vm.load("m", "at(2, -3, -6)").unwrap();
    tick(&vm, 1.0);
    run(&vm, 2, "start");
    // A game that never says it is in the race's car (too old to) is let be.
    vm.load("m", "people[2].car = false").unwrap();
    tick(&vm, 7.0);
    tick(&vm, 11.0);
    assert_eq!(vm.eval("return #sent_named('race:back')").unwrap(), json!(0));
    vm.load("m", "people[2].car = {object=102, driver=true}").unwrap();
    tick(&vm, 17.0);
    tick(&vm, 18.0);
    let backs = "local b = sent_named('race:back') return b";
    // A teleport up the track: sent back to the grid (next checkpoint 2).
    vm.load("m", "at(2, 0, 2000)").unwrap();
    tick(&vm, 19.0);
    assert_eq!(vm.eval(backs).unwrap(), json!([[2, "race:back", 1, 2]]));
    assert_eq!(last_said(&vm, 2), "Sent back to your last checkpoint: moved 2006 m in 1.0 s.");
    // Their game puts them back on the grid: a jump back is no gain, and fine.
    vm.load("m", "at(2, 0, -6)").unwrap();
    tick(&vm, 23.0);
    vm.load("m", "at(2, 0, 1500)").unwrap();
    vm.load("m", "at(2, 0, -5)").unwrap();
    tick(&vm, 24.0);
    assert_eq!(vm.eval("return #sent_named('race:back')").unwrap(), json!(1));
    // A checkpoint claimed out of the race's car is refused; in it, taken.
    let progress = "local p = sent_named('race:progress') return p[#p]";
    vm.load("m", "people[2].car = false; at(2, 0, 100)").unwrap();
    hit(&vm, 2, 1, 2);
    assert_eq!(vm.eval(progress).unwrap(), json!([2, "race:progress", 1, 2, false]));
    vm.load("m", "people[2].car = {object=102, driver=false}").unwrap();
    hit(&vm, 2, 1, 2);
    assert_eq!(vm.eval(progress).unwrap(), json!([2, "race:progress", 1, 2, false]));
    vm.load("m", "people[2].car = {object=102, driver=true}").unwrap();
    hit(&vm, 2, 1, 2);
    assert_eq!(vm.eval(progress).unwrap(), json!([2, "race:progress", 1, 3, true]));
    // Out of the race's car for 3 s: sent back to checkpoint 1 (next 3).
    vm.load("m", "people[2].car = false").unwrap();
    tick(&vm, 25.0);
    tick(&vm, 27.0);
    assert_eq!(vm.eval("return #sent_named('race:back')").unwrap(), json!(1));
    tick(&vm, 28.0);
    assert_eq!(vm.eval("local b = sent_named('race:back') return b[#b]").unwrap(), json!([2, "race:back", 1, 3]));
    assert_eq!(last_said(&vm, 2), "Sent back to your last checkpoint: out of the race's car.");
    // In another car: the same.
    vm.load("m", "people[2].car = {object=999, driver=true}").unwrap();
    tick(&vm, 32.0);
    tick(&vm, 35.0);
    assert_eq!(last_said(&vm, 2), "Sent back to your last checkpoint: in another car.");
    // Wrecked: a new car at their last checkpoint, once the server has them there.
    vm.load("m", "people[2].car = false; at(2, 50, 500)").unwrap();
    assert!(vm.fire_net("race:wrecked", Some(2), &[json!(1)]).is_empty());
    tick(&vm, 40.0);
    assert_eq!(vm.eval("return #cars").unwrap(), json!(1));
    vm.load("m", "at(2, 1, 101)").unwrap();
    tick(&vm, 41.0);
    assert_eq!(vm.eval("return cars[#cars]").unwrap(), json!([2, "abc123", true, [0, 100, 0], 0]));
    assert_eq!(vm.eval("local c = sent_named('race:car') return #c").unwrap(), json!(2));
    // Not again right away.
    assert!(vm.fire_net("race:wrecked", Some(2), &[json!(1)]).is_empty());
    tick(&vm, 42.0);
    assert_eq!(vm.eval("return #cars").unwrap(), json!(2));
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
    teleports, pressed, world = {}, false, nil
    teleport = {to=function(x, y, z) table.insert(teleports, {x, y, z}) end}
    pad = nil
    input = {pressed=function(k) return k == "e" and pressed end, overlay_busy=function() return false end,
        pad_pressed=function(b) return b == pad end}
"#;

fn client(with_engine: bool) -> Vm {
    client_with(with_engine, "")
}

/// A client whose engine has `extra` on top (more `race` bindings).
fn client_with(with_engine: bool, extra: &str) -> Vm {
    let vm = Vm::new("race", Limits::CLIENT, |_| {}).unwrap();
    vm.load("fixture", CLIENT_FIXTURE).unwrap();
    if with_engine {
        vm.load(
            "engine",
            "seats, ghosts, holds = {}, {}, {}
            race = {marks=function(l) table.insert(marks, l) return true end, world=function(w) world = w return true end,
                seat=function(c) table.insert(seats, c or false) return true end,
                ghost=function(on) table.insert(ghosts, on) return true end,
                hold=function(on) table.insert(holds, on) return true end}",
        )
        .unwrap();
        vm.load("extra", extra).unwrap();
    }
    vm.load("client.luau", CLIENT).unwrap();
    // What the script sent as it started, kept apart from what it sends after.
    vm.load("asked", "asked = emitted emitted = {}").unwrap();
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
            json!([0, -6, 0]),
            json!("airport"),
            json!({"hour": 21, "minute": 30, "weather": "rain", "traffic": false}),
        ],
    );
    // Moved once, beside the grid spot by the car's door, and the race's world held.
    assert_eq!(vm.eval("return teleports").unwrap(), json!([[-3, -6, 0]]));
    // The cars on the grid spot are ghosts to each other from now.
    assert_eq!(vm.eval("return ghosts").unwrap(), json!([true]));
    // The race's car comes: the player is put in it, once, and it is held
    // still until GO.
    tell(&vm, "race:car", &[json!(1), json!(102)]);
    tell(&vm, "race:car", &[json!(1), json!(102)]);
    tell(&vm, "race:car", &[json!(9), json!(555)]);
    assert_eq!(vm.eval("return seats").unwrap(), json!([102]));
    assert_eq!(vm.eval("return holds").unwrap(), json!([true]));
    assert_eq!(
        vm.eval("return world").unwrap(),
        json!({"hour": 21, "minute": 30, "weather": "rain", "traffic": false})
    );
    // Before the start: the grid spot, the first checkpoint as the one beam,
    // and the rest on the map.
    let kinds = "local l = marks[#marks] local k = {} for i, m in l do k[i] = m.kind end return k";
    assert_eq!(vm.eval(kinds).unwrap(), json!(["grid", "next", "after"]));
    // Counting down: the server started half a round trip (50 ms) earlier.
    tell(&vm, "race:countdown", &[json!(1), json!(3000)]);
    frame(&vm, 0.0);
    frame(&vm, 1.0);
    frame(&vm, 2.0);
    assert_eq!(
        vm.eval("return notes").unwrap(),
        json!(["You joined the airport race.", "3", "2", "1"])
    );
    assert_eq!(vm.eval("return holds").unwrap(), json!([true]));
    frame(&vm, 2.96);
    assert_eq!(vm.eval("return notes[#notes]").unwrap(), json!("GO!"));
    // Let go at GO, once.
    frame(&vm, 3.5);
    assert_eq!(vm.eval("return holds").unwrap(), json!([true, false]));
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
    // Ghosts until ten seconds after GO, then each car solid once apart.
    assert_eq!(vm.eval("return ghosts").unwrap(), json!([true]));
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
    // Finished: free to leave the car.
    assert_eq!(vm.eval("return seats").unwrap(), json!([102, false]));
    frame(&vm, 11.0);
    assert_eq!(
        vm.eval("return hud[2].spans[2][2]").unwrap(),
        json!("1st 1:01.2")
    );
    assert_eq!(vm.eval("return ghosts").unwrap(), json!([true]));
    frame(&vm, 12.97);
    assert_eq!(vm.eval("return ghosts").unwrap(), json!([true, false]));
    // Another race's end is not ours; ours clears everything (the car forgotten).
    tell(&vm, "race:end", &[json!(9), json!("x")]);
    assert!(vm.eval("return hud ~= nil").unwrap().as_bool().unwrap());
    tell(
        &vm,
        "race:end",
        &[json!(1), json!("Everyone has finished.")],
    );
    assert_eq!(
        vm.eval("return {hud == nil, notes[#notes], world == nil, seats[#seats]}").unwrap(),
        json!([true, "Everyone has finished.", true, false])
    );
}

#[test]
fn a_racer_who_gets_out_goes_back_to_their_last_checkpoint() {
    let vm = client_with(
        true,
        "respawns, done, wrecked = {}, 0, 0
        race.respawn = function(at, now) table.insert(respawns, {at or false, now or false}) return true end
        race.resets = function() return done, wrecked end",
    );
    let track = json!([[0, 0, 0], [0, 100, 0], [0, 200, 0]]);
    tell(&vm, "race:track", &[json!(1), track, json!(12), json!([0, -6, 0]), json!("airport"), json!(false)]);
    tell(&vm, "race:car", &[json!(1), json!(102)]);
    tell(&vm, "race:countdown", &[json!(1), json!(1000)]);
    frame(&vm, 0.0);
    // Before GO: no reset point (out of the car, they are put back in it where it is).
    assert_eq!(vm.eval("return #respawns").unwrap(), json!(0));
    frame(&vm, 1.0);
    // From GO: the grid, facing up the track.
    assert_eq!(
        vm.eval("return respawns").unwrap(),
        json!([[{"x": 0, "y": -6, "z": 0, "heading": 0}, false]])
    );
    // Once the server agrees the first checkpoint: there, facing the next.
    tell(&vm, "race:progress", &[json!(1), json!(3), json!(true)]);
    assert_eq!(
        vm.eval("return respawns[#respawns]").unwrap(),
        json!([{"x": 0, "y": 100, "z": 0, "heading": 0}, false])
    );
    // The host put us back: a ghost for a moment.
    vm.load("p", "done = 1").unwrap();
    frame(&vm, 2.0);
    assert_eq!(vm.eval("return {ghosts[#ghosts], notes[#notes]}").unwrap(), json!([true, "Back at your last checkpoint."]));
    // Wrecked: the server is asked for a new car, once.
    vm.load("p", "done, wrecked = 2, 1").unwrap();
    frame(&vm, 2.5);
    frame(&vm, 2.6);
    assert_eq!(vm.eval("return emitted").unwrap(), json!([["race:wrecked", 1]]));
    // The server sends us back: at once, to the point it names.
    tell(&vm, "race:back", &[json!(1), json!(2)]);
    assert_eq!(
        vm.eval("return respawns[#respawns]").unwrap(),
        json!([{"x": 0, "y": -6, "z": 0, "heading": 0}, true])
    );
    // The race over: no reset point.
    tell(&vm, "race:end", &[json!(1), json!("Everyone has finished.")]);
    assert_eq!(vm.eval("return respawns[#respawns]").unwrap(), json!([false, false]));
}

#[test]
fn the_client_shows_race_starts_and_opens_one_at_its_start() {
    let vm = client(true);
    tell(&vm, "race:starts", &[json!([{"name": "airport", "x": 0, "y": 50, "z": 0}]), json!(false)]);
    assert_eq!(
        vm.eval("local m = marks[#marks][1] return {#marks[#marks], m.kind, m.label}").unwrap(),
        json!([1, "start", "Race: airport"])
    );
    // The script asked for the starts when it started.
    assert_eq!(vm.eval("return asked").unwrap(), json!([["race:ask"]]));
    // Away from it: no prompt.
    frame(&vm, 1.0);
    assert_eq!(vm.eval("return hud == nil").unwrap(), json!(true));
    // At it: the prompt, and E asks the server to open it, once.
    vm.load("p", "pos = {x=2, y=47, z=0}; pressed = true").unwrap();
    frame(&vm, 2.0);
    frame(&vm, 2.5);
    assert_eq!(vm.eval("return hud[2].spans[1][2]").unwrap(), json!("Press E to start it"));
    assert_eq!(vm.eval("return emitted").unwrap(), json!([["race:open", "airport"]]));
    // Open to join: the prompt says so.
    tell(&vm, "race:starts", &[json!([{"name": "airport", "x": 0, "y": 50, "z": 0}]), json!("airport")]);
    frame(&vm, 5.0);
    assert_eq!(vm.eval("return hud[2].spans[1][2]").unwrap(), json!("Press E to join it"));
    // In a race, the starts leave the map.
    tell(&vm, "race:track", &[json!(4), json!([[0, 50, 0], [0, 150, 0]]), json!(12), json!([0, 44, 0]), json!("airport"), json!(false)]);
    assert_eq!(vm.eval("local k = {} for i, m in marks[#marks] do k[i] = m.kind end return k").unwrap(), json!(["grid", "finish"]));
}

#[test]
fn defining_a_race_shows_it_and_e_or_d_pad_left_adds_a_point() {
    let vm = client(true);
    tell(&vm, "race:draft", &[json!("docks"), json!(0), json!(false)]);
    frame(&vm, 1.0);
    assert_eq!(vm.eval("return hud[2].spans[1][2]").unwrap(), json!("E: set the start line"));
    // A press asks once, however long it is seen.
    vm.load("p", "pressed = true").unwrap();
    frame(&vm, 2.0);
    frame(&vm, 2.1);
    assert_eq!(vm.eval("return emitted").unwrap(), json!([["race:cp"]]));
    vm.load("p", "pressed = false").unwrap();
    tell(&vm, "race:draft", &[json!("docks"), json!(3), json!(true)]);
    frame(&vm, 3.0);
    assert_eq!(vm.eval("return {hud[2].spans[2][2], hud[3].spans[1][2]}").unwrap(), json!(["3", "E: add a checkpoint"]));
    // D-pad left does the same, on a pad sixm reads.
    vm.load("p", "pad = 'left'").unwrap();
    frame(&vm, 4.0);
    vm.load("p", "pad = nil").unwrap();
    assert_eq!(vm.eval("return #emitted").unwrap(), json!(2));
    // Done: the panel goes, and E is the game's again.
    tell(&vm, "race:draft", &[json!(null)]);
    assert_eq!(vm.eval("return hud == nil").unwrap(), json!(true));
    vm.load("p", "pressed = true").unwrap();
    frame(&vm, 5.0);
    assert_eq!(vm.eval("return #emitted").unwrap(), json!(2));
}

#[test]
fn an_older_host_gets_the_race_marks_without_starts() {
    let vm = Vm::new("race", Limits::CLIENT, |_| {}).unwrap();
    vm.load("fixture", CLIENT_FIXTURE).unwrap();
    vm.load(
        "engine",
        "race = {marks=function(l) if #l > 4 then error('at most 4 race marks') end for _, m in l do if m.kind == 'start' then error('unknown kind') end end table.insert(marks, l) return true end}",
    )
    .unwrap();
    vm.load("client.luau", CLIENT).unwrap();
    tell(&vm, "race:starts", &[json!([{"name": "airport", "x": 0, "y": 50, "z": 0}]), json!(false)]);
    assert_eq!(vm.eval("return #marks").unwrap(), json!(1));
    assert_eq!(vm.eval("return #marks[1]").unwrap(), json!(0));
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

#[test]
fn a_race_does_not_restore_a_finished_scene_or_override_a_fresh_join() {
    let vm = server();
    define(&vm);
    vm.load("scene", "people[2].zone = 1002").unwrap();
    open(&vm, 2, "airport");
    run(&vm, 2, "leave");
    assert_eq!(vm.eval("return people[2].zone").unwrap(), json!(1));
    open(&vm, 2, "airport");
    assert!(vm.fire_net("sixm:mode", Some(2), &[json!(false)]).is_empty());
    assert_eq!(vm.eval("return people[2].zone").unwrap(), json!(ZONE + 2));
    run(&vm, 2, "leave");
    assert_eq!(vm.eval("return people[2].zone").unwrap(), json!(0));
    vm.load("home", "people[2].zone = 7").unwrap();
    open(&vm, 2, "airport");
    vm.load("drop", "away = people[2]; people[2] = nil").unwrap();
    let p = json!({"id":2, "key":"k2"});
    assert!(vm.fire("player_left", std::slice::from_ref(&p)).is_empty());
    vm.load("back", "people[2] = away; people[2].zone = 0").unwrap();
    assert!(vm.fire("player_joined", &[p]).is_empty());
    assert_eq!(vm.eval("return people[2].zone").unwrap(), json!(0));
}
