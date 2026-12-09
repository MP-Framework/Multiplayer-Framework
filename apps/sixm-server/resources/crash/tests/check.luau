local fatal=assert(rx["sixm:fatal1"])
local function packet(src, ...) return fatal(src,...) end
local id="0123456789abcdef"
local args={id,"1796830200","event","c0000005","title","0123","35","unknown"}
local function run(src, t) packet(src,table.unpack(t)) end
local function eq(a,b) assert(a==b,tostring(a).." ~= "..tostring(b)) end
assert(rx["sixm:crash"]==nil)
run(1,args); eq(#lines,1);eq(#calls,1);eq(calls[1][2],"sixm:fatalack1");eq(calls[1][3],id)
assert(string.find(lines[1],"prior_play_context=unavailable",1,true))
run(1,args);eq(#lines,1);eq(#calls,2)
local changed=table.clone(args);changed[5]="larp";run(1,changed);eq(#calls,2)
hooks.player_left({id=1});run(2,args);eq(#lines,1);eq(#calls,3)
for _,c in ipairs({{1,"bad"},{2,"not-time"},{3,"now"},{4,"garbage"},{5,"arbitrary"},{6,"-1"},{7,"4294967296"},{8,"host-path"}}) do
    local a=table.clone(args);a[c[1]]=c[2];run(8,a)
end
packet(8,table.unpack(args,1,7)); packet(8,id,"1796830200","file","c0000005","title","none","35","unknown","extra")
eq(#lines,1);eq(#calls,3)
for i=1,12 do run(9,args) end
eq(#calls,7);eq(#lines,1)
time+=15;run(9,args);eq(#calls,8)
local v2=rx["sixm:crash2"];v2(7,"20261209153802","c0000005");eq(#lines,2);eq(#calls,9)
v2(7,"20261209153802","c0000005");eq(#lines,2);eq(#calls,10)
hooks.player_left({id=7});v2(7,"20261209153802","c0000005");eq(#lines,3)
time+=1;local later=table.clone(args);later[1]="fedcba9876543210";later[2]="1796800000";later[3]="file";run(10,later)
assert(string.find(lines[#lines],"time_basis=file",1,true));assert(string.find(lines[#lines],"reported_utc_s=1796800000",1,true))
time+=601;run(2,args);eq(#lines,5)
-- Changing the reporting client build does not change the original crash.
local migrated=table.clone(args);migrated[7]="36";local c0,l0=#calls,#lines
run(11,migrated);eq(#calls,c0+1);eq(#lines,l0)
-- Across distinct connections the global cap bounds both writes and ACKs.
time+=61;local ca,la=#calls,#lines
for src=1000,1119 do
    local fresh=table.clone(args);fresh[1]=string.format("%016x",src);run(src,fresh)
end
eq(#calls-ca,96);eq(#lines-la,96)
