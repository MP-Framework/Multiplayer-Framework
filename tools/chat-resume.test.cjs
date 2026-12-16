// node --test tools/chat-resume.test.cjs
const test = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const fs = require('node:fs');
const source = fs.readFileSync(require.resolve('../apps/sixm-server/resources/chat/ui/chat.js'), 'utf8');
test('a suspended draft keeps its code-point warning, a new edit does not', () => {
  const nodes = {}, events = {};
  const document = { getElementById(id) {
    return nodes[id] ??= {
      dataset:{codepoints:'200'}, addEventListener(){}, replaceChildren(){},
      focus(){}, setSelectionRange(){}
    };
  }};
  vm.runInNewContext(source, {document, window:{addEventListener(k,f){events[k]=f;}}});
  const show = (open,session,edit) => events.message({data:{type:'sixm-server-chat',open,session,edit}});
  show(true,1,1);
  const text = 'a'.repeat(200) + String.fromCodePoint(0x1f600);
  nodes.line.value = text;
  nodes.line.oninput({});
  const warning = nodes['chat-status'].textContent;
  assert.match(warning,/200/);
  show(false,1,1);
  show(true,2,1);
  assert.equal(nodes.line.value,text);
  assert.equal(nodes['chat-status'].textContent,warning);
  show(true,3,2);
  assert.equal(nodes.line.value,'');
  assert.equal(nodes['chat-status'].textContent,'');
});

test('a previous Tab answer cannot replace a same-text Tab in a fresh edit', async () => {
  const nodes = {}, events = {}, requests = [];
  const document = { getElementById(id) {
    return nodes[id] ??= {
      dataset:{codepoints:'200'}, addEventListener(){}, replaceChildren(){},
      focus(){}, setSelectionRange(){}
    };
  }};
  const context = vm.createContext({document, window:{addEventListener(k,f){events[k]=f;}},
    fetch(_, options) {
      return new Promise(resolve => requests.push({resolve, ...JSON.parse(options.body)}));
    }
  });
  vm.runInContext(source, context);
  const show = (open,session,edit) => events.message({data:{
    type:'sixm-server-chat',open,session,edit,initial:'/w Al'
  }});
  show(true,1,1);
  const old = vm.runInContext('complete()', context);
  show(false,1,1);
  show(true,2,2);
  const current = vm.runInContext('complete()', context);
  requests[0].resolve({json:()=>({ok:true,text:'/w #1 '})});
  await old;
  assert.equal(nodes.line.value,'/w Al');
  assert.equal(requests[1].step,0);
  assert.equal(requests[1].session,2);
  requests[1].resolve({json:()=>({ok:true,text:'/w #2 '})});
  await current;
  assert.equal(nodes.line.value,'/w #2 ');
});
test('an admin tag shows bold in its colour, the rest of the line as before', () => {
  const nodes = {}, events = {}, rows = [];
  const element = () => ({style:{}, children:[], append(...c){this.children.push(...c);}});
  const document = {
    getElementById(id) {
      return nodes[id] ??= {
        dataset:{codepoints:'200'}, addEventListener(){}, focus(){}, setSelectionRange(){},
        replaceChildren(){ if (id === 'history') rows.length = 0; }, append(r){ rows.push(r); },
        scrollHeight:0, clientHeight:0, scrollTop:0
      };
    },
    createElement: element, querySelector(){ return null; }
  };
  vm.runInNewContext(source, {document, window:{addEventListener(k,f){events[k]=f;}}});
  const line = [{text:'[Admin] ',color:[230,60,60],bold:true},{text:'Ann: ',color:[1,2,3]},{text:'hi',color:'text'}];
  events.message({data:{type:'sixm-server-chat',open:false,session:1,edit:1,lines:[line]}});
  const spans = rows[0].children;
  assert.deepEqual(spans.map(s => s.textContent), ['[Admin] ','Ann: ','hi']);
  assert.equal(spans[0].style.fontWeight,'700');
  assert.equal(spans[0].style.color,'rgb(230,60,60)');
  assert.equal(spans[1].style.fontWeight,undefined);
  assert.equal(spans[2].style.fontWeight,undefined);
});
test('mouse close, Escape and pad back close the active chat without sending its draft', () => {
  const nodes = {}, events = {}, requests = [];
  let pad;
  const document = {getElementById(id) {
    return nodes[id] ??= {dataset:{codepoints:'200'},addEventListener(){},replaceChildren(){},focus(){},setSelectionRange(){}};
  }};
  vm.runInNewContext(source, {document, window:{
    addEventListener(k,f){events[k]=f;}, SixMPad:{bind(_,handlers){pad=handlers;}}
  }, fetch(_,options){requests.push(JSON.parse(options.body));return Promise.resolve({json:()=>({})});}});
  events.message({data:{type:'sixm-server-chat',open:true,session:7,edit:1,initial:'draft'}});
  nodes.close.onclick();
  events.keydown({key:'Escape',preventDefault(){}});
  pad.back();
  assert.deepEqual(requests,Array(3).fill({action:'close',text:'',session:7}));
});
