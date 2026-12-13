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
