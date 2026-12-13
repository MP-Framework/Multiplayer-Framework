use sixm_script::{Limits, Vm};

#[test]
fn symbol_data_is_local_and_handles_do_not_survive_removal() {
    let vm = Vm::new("map_recipe", Limits::CLIENT, |_| {}).unwrap();
    vm.load("symbols.luau", include_str!("../../../examples/map_recipe/symbols.luau")).unwrap();
    vm.load("client.luau", include_str!("../../../examples/map_recipe/client.luau")).unwrap();
    vm.load("bounds.luau", r#"
        origin = {x=0,y=0,z=0}
        function player(id) if id == 7 then return current end end
        function make(n) return Symbols.add(n, "Point", 0, 1, 1, 5, 0) end
        assert(not make(0) and not make(0/0))
        assert(not Symbols.add(origin, "Bad", 0, 1, 1, 5, 101))
        handle = make(7)
        assert(not Symbols.read(handle, origin))
        current = {pos={x=3,y=4,z=90}}
        local row = Symbols.read(handle, origin)
        assert(row.x == 3 and not row.inside)
        row.label = "changed"
        assert(Symbols.read(handle, origin).label == "Point")
        current.pos.x = 4
        assert(not Symbols.read(handle, origin))
        assert(Symbols.remove(handle) and not Symbols.remove(handle))
        local other = make(origin)
        assert(other ~= handle and not Symbols.read(handle, origin))
        for i = 1,62 do assert(make(origin)) end
        assert(not make(origin))
        handle = other
    "#).unwrap();
    assert!(vm.fire("resource_stopping", &[]).is_empty());
    vm.load("stop.luau", "assert(not Symbols.remove(handle))").unwrap();
}
