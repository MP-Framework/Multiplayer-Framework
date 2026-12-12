// A FiveM page's callbacks through jQuery, XMLHttpRequest and fetch, in a
// real browser with the real bridge.
//   node tools/test_nui_fivem.cjs <path to Chrome or Edge>
const fs=require('node:fs'),os=require('node:os'),path=require('node:path');
const {spawnSync}=require('node:child_process');
const exe=process.argv[2];
if(!exe)throw Error('Pass the path to Chromium or Chrome.');
const root=path.resolve(__dirname,'..'), read=(p)=>fs.readFileSync(path.join(root,p),'utf8');
const tmp=fs.mkdtempSync(path.join(os.tmpdir(),'sixm-fivem-page-'));
const bridge=read('crates/sixm-nui-host/src/bridge.js')
  .replace('__RESOURCE_NAME__','"wk_test"').replace('__RESOURCE_ORIGIN__','location.origin');
const body=`
const got=[];
window.ipc={postMessage(text){const m=JSON.parse(text);got.push([m.route,m.data]);
  setTimeout(()=>window.__sixmReply(m.id,m.route==='thing'?{n:m.data.n+1}:'ok'),1);}};
const assert=(x,m)=>{if(!x)throw Error(m);};
$.ajaxSetup({headers:{'Content-Type':'application/json; charset=UTF-8'}});
(async()=>{try{
  assert(await $.post('https://wk_test/togglePower',JSON.stringify({a:1}))==='ok','jQuery post');
  assert((await $.post('http://wk_test/thing',JSON.stringify({n:4}))).n===5,'jQuery post with a table back');
  assert((await (await fetch('https://wk_test/thing',{method:'POST',body:'{"n":1}'})).json()).n===2,'fetch');
  const x=new XMLHttpRequest();x.responseType='json';x.open('POST','https://wk_test/thing');
  x.send('{"n":8}');await new Promise(r=>x.onload=r);
  assert(x.readyState===4&&x.status===200&&x.response.n===9,'XMLHttpRequest');
  assert(JSON.stringify(got[0])==='["togglePower",{"a":1}]','what the script got: '+JSON.stringify(got[0]));
  const other=new XMLHttpRequest();let failed=false;
  try{other.open('GET','data:text/plain,hi');other.send();await new Promise(r=>other.onloadend=r);}catch{failed=true;}
  assert(failed||got.length===4,'another request is no callback');
  document.body.dataset.result='PASS';
}catch(e){document.body.dataset.result=e.message;}})();`;
try{
  const p=path.join(tmp,'page.html');
  fs.writeFileSync(p,'<body><script>'+bridge+'</script><script>'+read('crates/sixm-nui-host/src/jquery-3.6.0.min.js')+'</script><script>'+body+'</script></body>');
  const result=spawnSync(exe,['--headless','--disable-gpu','--no-first-run','--no-default-browser-check','--disable-background-networking','--user-data-dir='+path.join(tmp,'profile'),'--virtual-time-budget=3000','--dump-dom',require('node:url').pathToFileURL(p).href],{encoding:'utf8',timeout:25000,windowsHide:true});
  if(result.error)throw result.error;
  if(!/<body[^>]*data-result="PASS"/.test(result.stdout))throw Error('fivem page: '+(result.stdout.match(/<body[^>]*>/)?.[0]||result.stderr));
  console.log('fivem page: passed');
}finally{fs.rmSync(tmp,{recursive:true,force:true,maxRetries:4,retryDelay:200});}
