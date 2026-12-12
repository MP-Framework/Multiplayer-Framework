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
check('examples/nui_mod_menu/ui/index.html',`
post({action:'sixm-mod-menu:show',revision:1,page:'Preferences',rows:[
{id:'section',label:'General',kind:'section'},
{id:'off',label:'Disabled',kind:'button',disabled:true},
{id:'scale',kind:'slider',label:'Scale',min:75,max:125,step:5,value:100},
{id:'name',kind:'text',label:'Name',value:'Trai',maxLength:16}
]});
assert(document.activeElement.dataset.id==='scale','Initial focus must skip disabled/static rows');
pad('up');assert(document.activeElement.dataset.id==='scale','D-pad Up must stop at the first row');
pad('right');
assert(sent[0]?.[1]?.value===105,'Slider must send 105, pad='+Boolean(window.SixMPad)+' focus='+document.activeElement.dataset.id);
await new Promise(r=>setTimeout(r,10));
pad('down');assert(document.activeElement.dataset.id==='name','Focus advances after callback');
pad('accept');assert(document.querySelector('[role=dialog]'),'Text editor must open from A');
pad('secondary');pad('back');assert(document.activeElement.value==='Trai','Cancel must preserve text');
pad('back');assert(sent.at(-1)[1].action==='back','Back must route exactly once');
`,'mod-menu');
check('mods/sixm/src/directory/index.html',`
const model={type:'sixm-directory',mode:'free',servers:[{id:'local',name:'City',mode:'free',tags:[],players:1,capacity:10,compatible:true}],setup:{name:'',target:''}};
post(model);pad('accept');
assert(document.querySelector('[role=dialog]'),'Welcome uses controller keyboard');
const key=()=>document.activeElement.textContent;
assert(key()==='1','Keyboard starts on the first key');
pad('left');pad('up');assert(key()==='1','Left/Up must not wrap to the opposite edge');
pad('right');assert(key()==='2','Right moves right');
pad('down');assert(key()==='W','Down moves down');
pad('left');assert(key()==='Q','Left moves left');
pad('up');assert(key()==='1','Up moves up');
pad('accept');pad('accept');pad('accept');
const done=[...document.querySelectorAll('[role=dialog] button')].find(el=>el.textContent==='Done');
done.click();assert(by('character').value==='111','Controller text did not reach the name field');
by('saveName').focus();pad('accept');assert(sent.at(-1)[0]==='/name','A must submit the valid name');
post({...model,setup:null});pad('tertiary');
assert(!by('guide').hidden,'Y must open guide');pad('back');assert(by('guide').hidden,'B must exit guide');
`,'welcome');

check('mods/sixm/src/directory/index.html',`
post({type:'sixm-rebinds',rows:[{id:'menu',label:'Server browser',group:'Shortcuts',key:118,pad:1,defaultKey:118,defaultPad:1}],
keys:[[118,'F7'],[119,'F8']],pads:[[0,'Unbound'],[1,'A']]});
assert(!by('rebinds').hidden,'Controls screen must be visible');
const picker=by('key-menu');
picker.focus();pad('accept');
assert(document.querySelector('[role=dialog]'),'A opens the binding picker');
pad('up');assert(document.activeElement.textContent==='F7','Picker does not wrap Up from the first option');
pad('down');pad('back');
assert(!document.querySelector('[role=dialog]')&&picker.value==='118'&&sent.length===0,'First B cancels the picker, not the controls screen');
pad('accept');pad('down');pad('accept');
assert(picker.value==='119','A confirms the highlighted option');
picker.value='119';picker.dispatchEvent(new Event('change'));
by('bindSave').click();
assert(sent[0]?.[0]==='/bindings-save'&&sent[0][1].rows[0].key===119,'Save must send the selected keyboard binding');
await new Promise(r=>setTimeout(r,10));
by('bindReset').click();
assert(by('key-menu').value==='118'&&!by('bindSave').disabled,'Reset must stage defaults rather than immediately saving');
pad('back');
assert(sent.filter(([route])=>route==='/close').length===1,'Controller back must close the modal exactly once');
`,'rebinds');
check('mods/sixm/src/directory/index.html',`
const hints=()=>[...new Set([...document.querySelectorAll('[data-talk-key]')].map(el=>el.textContent))].join();
post({type:'sixm-rebinds',rows:[{id:'menu',label:'Server browser',group:'Shortcuts',key:118,pad:0,defaultKey:118,defaultPad:0},
{id:'talk',label:'Proximity chat (hold to talk)',group:'Shortcuts',key:78,pad:0,defaultKey:78,defaultPad:0}],
keys:[[0,'Unbound'],[78,'N'],[118,'F7']],holdKeys:{talk:[[0,'Unbound'],[5,'Mouse 4'],[78,'N']]},pads:[[0,'Unbound'],[1,'A']],
voice:{current:{enabled:true,noiseSuppression:true,mic:250,output:150},defaults:{enabled:true,noiseSuppression:true,mic:250,output:150}}});
assert(hints()==='N','Hints start on the saved key');
pad('down');assert(document.activeElement===by('talkChange'),'Down from the Voice tab reaches the talk key');
pad('accept');
const picker=by('key-talk');
assert(!by('controlsPanel').hidden&&document.activeElement===picker,'Change opens the talk key under Controls');
assert([...picker.options].some(o=>o.textContent==='Mouse 4')&&![...by('key-menu').options].some(o=>o.textContent==='Mouse 4'),'Only talking offers the mouse');
picker.value='5';picker.dispatchEvent(new Event('change'));
assert(hints()==='N','An unsaved choice must not change the hints');
by('bindSave').click();await new Promise(r=>setTimeout(r,10));
assert(sent.at(-1)[0]==='/bindings-save'&&sent.at(-1)[1].rows[1].key===5,'Save sends the mouse button');
assert(hints()==='Mouse 4','Hints follow the saved key, got '+hints());
`,'talk-key');
check('mods/sixm/src/directory/index.html',`
post({type:'sixm-directory',mode:'free',servers:[{id:'first',name:'City',mode:'free',tags:[],players:1,capacity:10,compatible:true},
{id:'second',name:'Suburbs',mode:'free',tags:[],players:0,capacity:10,compatible:true}]});
pad('accept');
assert(sent[0]?.[0]==='/join'&&sent[0][1].id==='first','First A from a fresh directory must join the selected server');
await new Promise(r=>setTimeout(r,10));
pad('back');
assert(sent.filter(([route])=>route==='/close').length===1,'B closes the directory once');
`,'directory-a-b');
check('mods/sixm/src/directory/index.html',`
const model={type:'sixm-directory',mode:'free',servers:[{id:'story',name:'Story',mode:'story',tags:[],players:1,capacity:10,compatible:true}]};
post(model);
pad('accept');
assert(sent.length===1&&sent[0][0]==='/join','A reviews a mode switch, never immediately applies it');
await new Promise(r=>setTimeout(r,10));
post({...model,confirm:'story'});
pad('accept');
assert(sent.length===2&&sent[1][0]==='/switch','Second A must explicitly confirm the already-reviewed switch');
`,'directory-switch-confirm');
check('mods/sixm/src/directory/index.html',`
post({type:'sixm-directory',mode:'free',servers:[
  {id:'city',name:'City',mode:'free',tags:[],players:2,capacity:10,compatible:true},
  {id:'shore',name:'Shore',mode:'free',tags:[],players:1,capacity:10,compatible:true}
]});
pad('down');
assert(document.activeElement.dataset.server==='shore'&&by('serverName').textContent==='Shore','Down selection: '+JSON.stringify({focused:document.activeElement.dataset.server||document.activeElement.id||document.activeElement.tagName,selected:by('serverName').textContent,list:[...by('list').children].map(r=>r.dataset.server),mode:document.documentElement.dataset.sixmInput}));
pad('up');
assert(document.activeElement.dataset.server==='city'&&by('serverName').textContent==='City','Up moves back to the previous server and updates details');
pad('accept');assert(sent[0]?.[1]?.id==='city','The selected server and joined server must match');
`,'directory-directions');
check('apps/sixm-server/resources/chat/ui/index.html',`
post({type:'sixm-server-chat',open:true,lines:[],initial:'Keyboard test',history:[]});
const enter=(opts={})=>new KeyboardEvent('keydown',{bubbles:true,cancelable:true,key:'Enter',...opts});
by('line').dispatchEvent(enter({isComposing:true}));
by('line').dispatchEvent(enter({repeat:true}));
assert(sent.length===0,'Enter during composition or repeat must not send');
const key=enter({code:'NumpadEnter'});
by('line').dispatchEvent(key);
assert(key.defaultPrevented&&sent[0]?.[1]?.text==='Keyboard test','Enter must explicitly submit via chat route');
by('line').dispatchEvent(enter());
by('send').click();
assert(sent.length===1,'Click must not duplicate a pending Enter send');
post({type:'sixm-server-chat',open:false,lines:[],history:[]});
post({type:'sixm-server-chat',open:true,lines:[],initial:'Mouse test',history:[]});
by('send').click();
assert(sent.at(-1)?.[1]?.text==='Mouse test','Send button must call the chat action directly');
post({type:'sixm-server-chat',open:false,lines:[],history:[]});
post({type:'sixm-server-chat',open:true,lines:[],initial:'Hello',history:[]});
pad('accept');assert(document.querySelector('[role=dialog]'),'A must open chat keyboard');
pad('secondary');
[...document.querySelectorAll('[role=dialog] button')].find(el=>el.textContent==='Done').click();
assert(by('line').value==='Hell','X must delete while editing');
pad('secondary');assert(sent.at(-1)[1].text==='Hell'&&sent.at(-1)[1].action==='send','X must send draft outside keyboard');
`,'chat');
}finally{fs.rmSync(tmp,{recursive:true,force:true,maxRetries:4,retryDelay:200});}