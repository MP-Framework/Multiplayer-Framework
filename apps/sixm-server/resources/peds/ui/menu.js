'use strict';
const $=id=>document.getElementById(id);
const panel=$('panel'), rows=$('rows'), status=$('status');
let model=null, epoch=0, busy=false, lastRevision=-1;
function text(el,value){el.textContent=typeof value==='string'?value:'';}
function focus(id){[...rows.querySelectorAll('[data-id]')].find(x=>x.dataset.id===id&&!x.disabled)?.focus({preventScroll:true});}
function disable(value){
  for(const el of rows.querySelectorAll('[data-id]'))el.disabled=value||el.dataset.disabled==='true';
}
async function send(action,id,value){
  if(!model || (busy&&action==='select'))return;
  const yours=++epoch;busy=true;disable(true);
  try{
    const response=await fetch('/mod-menu-action',{method:'POST',headers:{'Content-Type':'application/json'},
      body:JSON.stringify({action,id,value,revision:model.revision})});
    const result=await response.json();
    if(yours===epoch && result?.error)text(status,result.error);
  }catch(_){if(yours===epoch)text(status,'Could not reach the resource.');}
  finally{if(yours===epoch){busy=false;disable(false);}}
}
function render(next){
  const wasHidden=panel.hidden, prevId=document.activeElement?.dataset?.id;
  model=next;busy=false;epoch++;
  panel.hidden=false;text($('eyebrow'),next.title);text($('title'),next.page);
  text($('description'),next.description);text(status,next.note);$('back').hidden=!next.canBack;
  rows.replaceChildren();
  for(const r of next.rows){
    if(!r||typeof r.id!=='string'||!['button','toggle','choice','submenu'].includes(r.kind))continue;
    const entry=document.createElement('div'), info=document.createElement('div'), label=document.createElement('strong');
    entry.className='row';text(label,r.label);info.append(label);
    if(r.detail){const detail=document.createElement('small');text(detail,r.detail);info.append(detail);}
    const control=document.createElement(r.kind==='choice'?'select':'button');
    control.dataset.id=r.id;control.dataset.disabled=String(r.disabled===true);control.disabled=r.disabled===true;
    control.setAttribute('aria-label',r.label);
    if(r.kind==='choice'){
      for(const o of Array.isArray(r.options)?r.options:[]){
        const option=document.createElement('option');option.value=o.id;text(option,o.label);control.append(option);
      }
      control.value=r.value;control.onchange=()=>send('select',r.id,control.value);
    }else{
      control.type='button';
      text(control,r.kind==='toggle'?(r.value?'On':'Off'):r.kind==='submenu'?'Open':'Select');
      if(r.kind==='toggle')control.setAttribute('aria-pressed',String(r.value===true));
      control.onclick=()=>send('select',r.id,r.kind==='toggle'?!r.value:undefined);
    }
    entry.append(info,control);rows.append(entry);
  }
  if(prevId)focus(prevId);
  if(wasHidden||!panel.contains(document.activeElement))rows.querySelector('[data-id]:not(:disabled)')?.focus();
}
window.addEventListener('message',({data:d})=>{
  if(!Number.isSafeInteger(d?.revision) || d.revision<=lastRevision)return;
  if(d.action==='sixm-mod-menu:hide'){
    lastRevision=d.revision;epoch++;busy=false;model=null;panel.hidden=true;rows.replaceChildren();
  }else if(d.action==='sixm-mod-menu:show'&&Array.isArray(d.rows)){
    lastRevision=d.revision;render(d);
  }
});
$('close').onclick=()=>send('close');$('back').onclick=()=>send('back');
window.addEventListener('keydown',e=>{
  if(!model||e.repeat)return;
  if(typeof model.closeKey==='string'&&e.key.toLowerCase()===model.closeKey.toLowerCase()){e.preventDefault();void send('close');return;}
  if(e.key==='Escape'||(e.key==='Backspace'&&e.target?.tagName!=='SELECT')){e.preventDefault();void send('back');return;}
  if(!['ArrowUp','ArrowDown'].includes(e.key)||e.target?.tagName==='SELECT')return;
  const candidates=[...rows.querySelectorAll('[data-id]:not(:disabled)')];
  if(!candidates.length)return;
  const i=candidates.indexOf(document.activeElement);
  const next=i<0?0:(i+(e.key==='ArrowDown'?1:candidates.length-1))%candidates.length;
  e.preventDefault();candidates[next].focus();
});
