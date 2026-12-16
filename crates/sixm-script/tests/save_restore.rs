use sixm_script::{Limits, Vm};

#[test]
fn reconnect_only_restores_position_when_the_player_has_moved() {
    let vm = Vm::new("save-test", Limits::CLIENT, |_| {}).unwrap();
    let setup = r#"
        local handler
        local pos = {x=4,y=5,z=6}
        local local_player = true
        local calls = 0
        -- save also listens for save:dress (clothes again after a death).
        net = {on = function(event, cb) if event == "save:restore" then handler = cb end end, emit = function() end}
        teleport = {to = function() calls += 1 end}
        function me() return if local_player then {id=1} else nil end
        function player(id) assert(id == 1); return {pos=pos} end
        function set_interval() end
        function set_timeout() end
    "#;
    let check = r#"
        handler({x=4,y=5,z=6})
        handler({x=4.1,y=5,z=6})
        assert(calls == 0, "already there: no engine teleport")
        handler({x=4,y=5,z=6.5})
        assert(calls == 1, "a different level still restores the position")
        pos = nil
        handler({x=4,y=5,z=6})
        assert(calls == 2, "missing coordinates must not skip a restore")
        local_player = false
        handler({x=4,y=5,z=6})
        assert(calls == 3, "missing local player must not skip a restore")
    "#;
    let script = include_str!("../../../apps/sixm-server/resources/save/client.luau");
    vm.load("save-restore", &format!("{setup}\n{script}\n{check}")).unwrap();
}
