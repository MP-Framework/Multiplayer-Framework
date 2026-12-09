/// Run the deployed Luau handler and its validation/receipt cases with no network.
#[test]
fn receipt_contract() -> mlua::Result<()> {
    let lua = mlua::Lua::new();
    for script in [
        include_str!("../resources/crash/tests/mock_host.luau"),
        include_str!("../resources/crash/server.luau"),
        include_str!("../resources/crash/tests/check.luau"),
    ] {
        lua.load(script).exec()?;
    }
    Ok(())
}
