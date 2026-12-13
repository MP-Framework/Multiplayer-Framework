use serde_json::json;
use sixm_script::{Limits, Vm};

fn start(name: &str, client: bool) -> Vm {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(name);
    let source = std::fs::read_to_string(dir.join("resource.toml")).unwrap();
    let manifest: toml::Value = toml::from_str(&source).unwrap();
    let (side, limits) = if client { ("client_scripts", Limits::CLIENT) } else { ("server_scripts", Limits::SERVER) };
    let vm = Vm::new(name, limits, |_| {}).unwrap();
    vm.load("fixtures", if client { r#"
        ui = {page=function(p) page=p; return true end, notify=function(s) msg=s end}
    "# } else { r#"
        clock, x, points, zone = 0, 0, 0, 0
        function now() return clock end
        function player(id) return {id=id, zone=zone, key="test", pos={x=x,y=0,z=0}} end
        function notice(id,s) assert(id == 1); msg=s end
        function spawn_car(id,m,opt) assert(id==1 and m=="3d45e1e69ec09232" and opt.handoff); return 3 end
        function set_interval(ms,f) tick=f end
        store = {get=function(k) assert(k=="points:test"); return points end,
                 set=function(k,v) assert(k=="points:test"); points=v end}
    "# }).unwrap();
    let files = manifest[side].as_array().unwrap();
    assert!(!files.is_empty());
    for f in files {
        let file = f.as_str().unwrap();
        assert_eq!(file, if client { "client.luau" } else { "server.luau" });
        vm.load(file, &std::fs::read_to_string(dir.join(file)).unwrap()).unwrap();
    }
    assert!(vm.fire("resource_started", &[json!(name)]).is_empty());
    vm
}

fn run(vm: &Vm, command: &str, args: &[String], check: &str) {
    vm.command(command, 1, args, command).unwrap().unwrap();
    vm.load("check", check).unwrap();
}

#[test]
fn greetings_and_free_samples() {
    run(&start("hello", false), "demohello", &[], "assert(msg=='Hello from the server')");
    let vm = start("hello", true);
    vm.load("page", "assert(page.rows[1].id=='hello')").unwrap();
    assert!(vm.fire("menu_select", &[json!("hello")]).is_empty());
    vm.load("check", "assert(msg=='Hello from this screen')").unwrap();
    let shop = start("shop", false);
    run(&shop, "demoshop", &[], "assert(string.find(msg,'Free postcards'))");
    run(&shop, "demoshop", &["sky".into()], "assert(msg=='Blue skies!')");
}

#[test]
fn checkpoints_and_timeouts() {
    let vm = start("race", false);
    run(&vm, "demolap", &[], r#"
        tick(); assert(string.find(msg,"Go 40"))
        x=40; tick(); assert(string.find(msg,"Checkpoint"))
        x=5; clock=10; tick(); assert(msg=="Lap: 10.00 seconds")
    "#);
    run(&vm, "demolap", &[], "clock=130; tick(); assert(msg=='Lap expired')");
    let vm = start("delivery", false);
    run(&vm, "demodeliver", &[], r#"
        x=59; tick(); assert(points==0)
        x=60; tick(); tick(); assert(points==1)
        clock=10
    "#);
    run(&vm, "demodeliver", &[], "x=0; clock=100; tick(); assert(points==1 and msg=='Time up')");
    run(&vm, "demodeliver", &[], "zone=1; tick(); zone=0; x=80; tick(); assert(points==1)");
}
