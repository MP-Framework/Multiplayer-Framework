'use strict';
const {test}=require('node:test'), assert=require('node:assert/strict');
const fs=require('node:fs'), vm=require('node:vm'), path=require('node:path');
const window={};
vm.runInNewContext(fs.readFileSync(path.join(__dirname,'menu-kit.js'),'utf8'),{window});
const {createActions}=window.SixMMenu;
const deferred=()=>{let resolve;const promise=new Promise(r=>{resolve=r;});return {promise,resolve};};
test('single-flight callbacks and close interrupt', async()=>{
  const q=[], errors=[], busy=[];
  const actions=createActions({onBusy:v=>busy.push(v),onError:(...a)=>errors.push(a),request:(route)=>{const d=deferred();q.push({route,...d});return d.promise;}});
  const save=actions.run('save');
  await actions.run('save');
  const close=actions.run('close',{}, {interrupt:true});
  assert.deepEqual(q.map(x=>x.route),['save','close']);
  q[0].resolve({error:'stale save'});await save;
  q[1].resolve({ok:true});await close;
  assert.deepEqual(errors,[]);
  assert.deepEqual(busy,[true,true,false]);
});
test('park invalidates callbacks and rejects invalid routes',async()=>{
  const errors=[], busy=[], d=deferred();
  let calls=0;
  const actions=createActions({onBusy:v=>busy.push(v),onError:(...a)=>errors.push(a),request:()=>{calls++;return d.promise;}});
  await actions.run('../name');
  const req=actions.run('name');actions.reset();d.resolve({error:'old page'});await req;
  assert.equal(calls,1);
  assert.deepEqual(errors,[]);
  assert.deepEqual(busy,[true]);
});
