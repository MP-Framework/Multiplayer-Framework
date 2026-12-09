use mlua::Lua;
#[test]
fn receipt_contract() -> mlua::Result<()> {
    let l = Lua::new();
    l.load(
        r#"local handlers={} local lifecycle={} local output={} local receipts={}
 net={on=function(n,cb) handlers[n]=cb end, emit=function(...) table.insert(receipts,{...}) end}
 on=function(n,cb) lifecycle[n]=cb end
 print=function(txt) table.insert(output,txt) end
 test={handlers=handlers,life=lifecycle,out=output,acks=receipts}"#,
    )
    .exec()?;
    l.load(include_str!("../resources/crash/server.luau"))
        .exec()?;
    l.load(r#"local f=test.handlers["sixm:crash2"]
 local id="20261208120000"; local code="c0000005"
 f(17,"bad",code);f(17,id,"private/raw"); assert(#test.acks==0 and #test.out==0)
 f(17,id,code);f(17,id,code);assert(#test.out==1 and #test.acks==2)
 assert(test.acks[1][1]==17 and test.acks[1][2]=="sixm:crashack2" and test.acks[1][3]==id and test.acks[1][4]==code)
 assert(test.out[1]=="CRASH from=17 id="..id.." n=0 exception="..code)
 test.handlers["sixm:crash"](20,"ff","0","legacy"); assert(#test.out==2 and #test.acks==2)
 test.life.player_left({id=17}); f(17,id,code); assert(#test.out==3 and #test.acks==3)
 "#).exec()?;
    println!(
        "PASS: real Luau resource with mock net: invalid, duplicate, targeted receipt, legacy and cleanup"
    );
    Ok(())
}
