const assert=require('node:assert/strict'),fs=require('node:fs'),os=require('node:os'),path=require('node:path');
const {spawnSync}=require('node:child_process');
const exe=process.argv[2];
if(!exe)throw Error('Pass the path to Chromium or Chrome.');
const root=path.resolve(__dirname,'..'), read=(p)=>fs.readFileSync(path.join(root,p),'utf8');
const tmp=fs.mkdtempSync(path.join(os.tmpdir(),'sixm-pad-smoke-'));
const bridge=read('crates/sixm-nui-host/src/bridge.js')
  .replace('__RESOURCE_NAME__','"smoke"').replace('__RESOURCE_ORIGIN__','location.origin')
  // Replace only transport. The controller bridge and actual menu scripts run unchanged.
  .replace('window.fetch = async function(input, init) {','window.fetch = async function(input, init) { return window._handle(input,init);');
const common=String.raw`
const by=id=>document.getElementById(id), sent=[];
window._handle=async(route,init)=>{sent.push([route,JSON.parse(init.body)]);return {ok:true,json:async()=>({ok:true})};};
const post=data=>dispatchEvent(new MessageEvent('message',{data}));
const pad=action=>post({type:'sixm-controller',action});
const assert=(x,message)=>{if(!x)throw Error(message);};
`;
function check(entry,body,label){
  const base=path.posix.dirname(entry);
  const inline=read(entry)
    .replace(/<link rel="stylesheet" href="([^"]+)">/g,(_,s)=>'<style>'+read(base+'/'+s)+'</style>')
    .replace(/<script defer src="([^"]+)"><\/script>/g,(_,s)=>'<script>'+ 'document.addEventListener("DOMContentLoaded",()=>{'+read(base+'/'+s)+'\n});</script>')
    .replace('</body>','<script>'+bridge+'\n'+common+'\n'+
      'document.addEventListener("DOMContentLoaded",async()=>{try{'+body+
      '\n document.body.dataset.result="PASS";}catch(e){document.body.dataset.result=e.message;}});</script></body>');
  const p=path.join(tmp,label+'.html');fs.writeFileSync(p,inline);
  const result=spawnSync(exe,['--headless','--disable-gpu','--no-first-run','--no-default-browser-check','--disable-background-networking','--user-data-dir='+path.join(tmp,label),'--virtual-time-budget=1500','--dump-dom',require('node:url').pathToFileURL(p).href],{encoding:'utf8',timeout:25000,windowsHide:true});
  if(result.error)throw result.error;
  if(!/<body[^>]*data-result="PASS"/.test(result.stdout))throw Error(label+': '+(result.stdout.match(/<body[^>]*>/)?.[0]||result.stderr));
  console.log(label+': passed');
}
try{
check('apps/sixm-server/resources/roster/ui/index.html',`
const fake=Array.from({length:500},(_,i)=>({id:i+1,name:i===0?'Self <img src=x>':'Player '+(i+1),self:i===0}));
const part=(id, first, rows)=>post({type:'sixm-roster-part', id, first, rows});
post({type:'sixm-roster-start', id:1, total:fake.length, mode:'free', latency:25});
part(1,1,fake.slice(0,64));
post({type:'sixm-roster-commit', id:1});
assert(by('roster').hidden,'Incomplete snapshots never shown');
for(let i=64;i<fake.length;i+=64)part(1,i+1,fake.slice(i,i+64));
post({type:'sixm-roster-commit', id:1});
assert(!by('roster').hidden,'Roster opens when a complete snapshot arrives');
assert(by('members').children.length===500,'500 members rendered');
assert(by('total').textContent==='500','Count reflects all members');
assert(by('latency').textContent==='Server ping: 25 ms','Real RTT exposed');
assert(by('members').querySelector('[aria-current=true] .label').textContent==='Self <img src=x>','Own name displayed literally');
assert(!by('members').querySelector('img'),'Names do not create markup');
by('search').value='#500';by('search').dispatchEvent(new Event('input'));
assert(by('members').children.length===1,'ID filter');
pad('secondary');
assert(document.querySelector('[role=dialog]'),'Controller can open search keyboard');
pad('back');pad('back');
await Promise.resolve();
assert(sent.length===1&&sent[0][0].endsWith('/roster-close'),'Controller closes via scoped callback');
await new Promise(resolve=>setTimeout(resolve,10));
post({type:'sixm-roster-close'});
assert(by('roster').hidden,'Host close hides roster');
post({type:'sixm-roster-start', id:2, total:1});
part(2,1,fake.slice(0,1));post({type:'sixm-roster-commit',id:2});
dispatchEvent(new KeyboardEvent('keydown',{key:String.fromCharCode(96),code:'Backquote'}));
await Promise.resolve();
assert(sent.length===2,'Backtick closes focused roster');
`,'roster');
}finally{fs.rmSync(tmp,{recursive:true,force:true});}
