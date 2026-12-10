(() => {
'use strict';
const $=id=>document.getElementById(id), root=$('rebinds'), body=$('bindRows'), status=$('bindStatus');
let model=null,draft=[],saved=[],pending=false,epoch=0;
const snapshot=()=>draft.map(r=>({id:r.id,key:r.key,pad:r.pad}));
const dirty=()=>JSON.stringify(snapshot())!==JSON.stringify(saved);
function text(message){status.textContent=message;}
function buttons(){ $('bindSave').disabled=pending||!dirty();$('bindReset').disabled=pending; }
function draw(){
  body.replaceChildren();let group;
  for(const row of draft){
    if(group!==row.group){group=row.group;const heading=document.createElement('h2');heading.textContent=group;body.append(heading);}
    const line=document.createElement('div');line.className='bindRow';
    const label=document.createElement('label');label.textContent=row.label;label.htmlFor='key-'+row.id;line.append(label);
    for(const [field,list,caption] of [['key',model.keys,'Keyboard'],['pad',model.pads,'Controller']]){
      const picker=document.createElement('select');picker.id=field+'-'+row.id;
      picker.setAttribute('aria-label',row.label+' ('+caption+')');
      for(const [id,name] of list){const option=document.createElement('option');option.value=id;option.textContent=name;picker.append(option);}
      picker.value=row[field];picker.onchange=()=>{row[field]=Number(picker.value);text('Unsaved changes');buttons();};
      line.append(picker);
    }
    body.append(line);
  }
  buttons();
}
async function request(route,data={}){
  if(pending)return false;
  pending=true;const same=++epoch;buttons();
  try{
    const res=await fetch('/'+route,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(data)});
    const reply=await res.json();
    if(same!==epoch||!model)return false;
    if(!reply?.ok){text(reply?.error||'Could not apply changes.');return false;}
    return true;
  }catch(_){if(same===epoch)text('Could not reach SixM. Try again.');return false;}
  finally{if(same===epoch){pending=false;buttons();}}
}
$('bindSave').onclick=async()=>{
  if(!dirty())return;
  const payload=snapshot();
  if(await request('bindings-save',{rows:payload})){saved=payload;text('Bindings saved on this PC.');buttons();}
};
$('bindReset').onclick=()=>{
  for(const r of draft){r.key=r.defaultKey;r.pad=r.defaultPad;}
  draw();$('bindReset').focus();text('Defaults selected. Save to apply them.');
};
function close(){void request('close');}
$('bindCancel').onclick=close;
window.addEventListener('keydown',e=>{
  if(root.hidden||e.isComposing||e.key!=='Escape')return;
  e.preventDefault();e.stopImmediatePropagation();if(!e.repeat)close();
},true);
window.SixMPad?.bind(root,{
  preferred:()=>body.querySelector('select'),back:close,
  handle(action,active){
    if(action==='up'||action==='down'){
      const select=[...body.querySelectorAll('select')],i=select.indexOf(active);
      if(i<0)select[0]?.focus();else if(i+(action==='down'?2:-2)>=select.length)$('bindCancel').focus();
      else {const el=select[Math.max(i%2,i+(action==='down'?2:-2))];el?.focus();el?.scrollIntoView({block:'nearest'});}
      return true;
    }
    if(action==='secondary'&&!$('bindSave').disabled){$('bindSave').click();return true;}
    return false;
  },
});
Object.defineProperty(window,'SixMRebinds',{value:Object.freeze({
  show(data){
    if(!Array.isArray(data.rows)||!Array.isArray(data.keys)||!Array.isArray(data.pads))return;
    // Model echoes after save must not overwrite a player's newer unsaved draft.
    if(model&&!root.hidden)return;
    model=data;draft=data.rows.map(r=>({...r}));saved=snapshot();pending=false;epoch++;
    draw();body.scrollTop=0;body.querySelector('select')?.focus();
    text('Choose a key or controller button. Changes apply after Save.');
  },
  hide(){model=null;draft=[];saved=[];pending=false;epoch++;body.replaceChildren();},
})});
})();