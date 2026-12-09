use mlua::Lua;
fn main() {
    let lua=Lua::new();
    for path in std::env::args().skip(1) {
        let f=std::fs::read_to_string(&path).unwrap();
        lua.load(f.as_str()).set_name(&path).exec().unwrap();
    }
    println!("Luau fatal resource integration checks passed");
}
