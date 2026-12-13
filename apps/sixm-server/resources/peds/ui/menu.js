'use strict';
const $=id=>document.getElementById(id);
const panel=$('panel'), rows=$('rows'), status=$('status');
let model=null, epoch=0, busy=false, lastRevision=-1, remembered=null;
function text(el,value){el.textContent=typeof value==='string'?value:'';}
const inputs=()=>[...rows.querySelectorAll('[data-id]:not(:disabled)')];
function focus(el){if(el){el.focus({preventScroll:true});el.scrollIntoView({block:'nearest'});}}
function disable(value){
  for(const el of rows.querySelectorAll('button,input,select'))el.disabled=value||el.dataset.disabled==='true';
}
async function send(action,id,value){
  if(!model || (busy&&action==='select'))return;
  const el=document.activeElement;
  remembered=id||el?.dataset?.id||remembered;
  const yours=++epoch;busy=true;disable(true);
  try{
    const response=await fetch('/mod-menu-action',{method:'POST',headers:{'Content-Type':'application/json'},
      body:JSON.stringify({action,id,value,revision:model.revision})});
    const result=await response.json();
    if(yours===epoch && result?.error)text(status,result.error);
  }catch(_){if(yours===epoch)text(status,'Could not reach the resource.');}
  finally{
    if(yours===epoch){
      busy=false;disable(false);
      if(!panel.contains(document.activeElement))focus(inputs().find(node=>node.dataset.id===remembered));
    }
  }
}
function render(next){
  const wasHidden=panel.hidden, prevId=document.activeElement?.dataset?.id||remembered;
  const scroll=rows.scrollTop, samePage=model?.page===next.page;
  const addition=samePage && next.rows.some(r=>r.id==='tools') && !model.rows.some(r=>r.id==='tools');
  const keep=addition && panel.contains(document.activeElement) && !rows.contains(document.activeElement);
  model=next;busy=false;epoch++;
  panel.dataset.large=next.large?'yes':'no';
  panel.hidden=false;text($('eyebrow'),next.title);text($('title'),next.page);
  text($('description'),next.description);$('description').hidden=!next.description;
  text(status,next.note);$('back').hidden=!next.canBack;
  rows.replaceChildren();
  for(const r of next.rows){
    if(!r||typeof r.id!=='string'||!['button','toggle','choice','submenu','slider','text','section','info'].includes(r.kind))continue;
    const entry=document.createElement(r.kind==='section'?'h2':'div');
    entry.className='row kind-'+r.kind;
    if(r.kind==='section'){text(entry,r.label);rows.append(entry);continue;}
    const info=document.createElement('div'), label=document.createElement('strong');
    text(label,r.label);info.append(label);
    if(r.detail){const detail=document.createElement('small');text(detail,r.detail);info.append(detail);}
    entry.append(info);
    if(r.kind==='info'){
      const value=document.createElement('span');value.className='info-value';text(value,r.value);entry.append(value);rows.append(entry);continue;
    }
    const tag=r.kind==='choice'?'select':r.kind==='slider'||r.kind==='text'?'input':'button';
    const control=document.createElement(tag);
    control.dataset.id=r.id;control.dataset.disabled=String(r.disabled===true);control.disabled=r.disabled===true;
    control.setAttribute('aria-label',r.label);
    if(r.kind==='choice'){
      for(const o of Array.isArray(r.options)?r.options:[]){
        const option=document.createElement('option');option.value=o.id;text(option,o.label);control.append(option);
      }
      control.value=r.value;control.onchange=()=>send('select',r.id,control.value);
      entry.append(control);
    }else if(r.kind==='slider'){
      const wrap=document.createElement('div'), out=document.createElement('output');
      wrap.className='field slider';control.type='range';control.min=r.min;control.max=r.max;control.step=r.step;control.value=r.value;
      out.textContent=control.value;control.oninput=()=>{out.textContent=control.value;};
      control.onchange=()=>send('select',r.id,control.valueAsNumber);wrap.append(control,out);entry.append(wrap);
    }else if(r.kind==='text'){
      const wrap=document.createElement('form'), save=document.createElement('button');wrap.className='field text-field';
      control.type='text';control.maxLength=r.maxLength;control.placeholder=r.placeholder||'';control.value=r.value||'';
      control.autocomplete='off';control.spellcheck=false;
      save.type='button';save.textContent='Save';save.disabled=control.disabled;save.dataset.disabled=control.dataset.disabled;
      const commit=()=>{if(!control.disabled)void send('select',r.id,control.value);};
      save.onclick=commit;
      wrap.onsubmit=e=>{e.preventDefault();commit();};
      control.addEventListener('sixm-save-text',commit);
      control.addEventListener('keydown',e=>{
        if(e.key==='Enter'&&!e.isComposing&&e.keyCode!==229){e.preventDefault();if(!e.repeat)commit();}
      });
      wrap.append(control,save);entry.append(wrap);
    }else{
      control.type='button';
      text(control,r.kind==='toggle'?(r.value?'On':'Off'):r.kind==='submenu'?(r.actionLabel||'Open ›'):(r.actionLabel||'Run'));
      if(r.kind==='toggle')control.setAttribute('aria-pressed',String(r.value===true));
      control.onclick=()=>send('select',r.id,r.kind==='toggle'?!r.value:undefined);
      entry.append(control);
    }
    rows.append(entry);
  }
  if(samePage)rows.scrollTop=scroll;
  if(keep)return;
  if(wasHidden||!panel.contains(document.activeElement))focus((addition&&inputs().find(el=>el.dataset.id===prevId))||inputs().find(el=>el.dataset.id===next.cursor)||(samePage&&inputs().find(el=>el.dataset.id===prevId))||inputs()[0]||$('close'));
}
window.addEventListener('message',({data:d})=>{
  if(!Number.isSafeInteger(d?.revision) || d.revision<=lastRevision)return;
  if(d.action==='sixm-mod-menu:hide'){
    lastRevision=d.revision;epoch++;busy=false;model=null;remembered=null;
    window.SixMPad?.dismiss(false,false);panel.hidden=true;rows.replaceChildren();
  }else if(d.action==='sixm-mod-menu:show'&&Array.isArray(d.rows)){
    lastRevision=d.revision;render(d);
  }
});
$('close').onclick=()=>send('close');$('back').onclick=()=>send('back');
function move(delta,wrap=true){
  const list=inputs();if(!list.length)return;
  const i=list.indexOf(document.activeElement);
  const next=i+delta;
  focus(list[i<0?0:wrap?(next+list.length)%list.length:Math.max(0,Math.min(next,list.length-1))]);
}
window.addEventListener('keydown',e=>{
  if(!model||e.isComposing)return;
  if(typeof model.closeKey==='string'&&e.key.toLowerCase()===model.closeKey.toLowerCase()){if(!e.repeat){e.preventDefault();void send('close');}return;}
  if(e.key==='Escape'){if(!e.repeat){e.preventDefault();void send('back');}return;}
  if(!['ArrowUp','ArrowDown'].includes(e.key)||e.target?.matches?.('select,input[type=text]'))return;
  e.preventDefault();move(e.key==='ArrowDown'?1:-1);
});
window.SixMPad?.bind(panel,{
  preferred:()=>inputs()[0]||$('close'),
  back:()=>void send('back'),
  keyboard:el=>({done:()=>el.dispatchEvent(new Event('sixm-save-text'))}),
  handle(action,active){
    if(!model)return true;
    if(action==='back')return false;
    if(busy)return true;
    if(action==='secondary'){void send('close');return true;}
    if(action==='up'||action==='down'){move(action==='down'?1:-1,false);return true;}
    if(action==='page_up'||action==='page_down'){
      inputs().find(el=>el.dataset.id===(action==='page_up'?'prev':'next'))?.click();
      return true;
    }
    if(active?.type==='range'){
      if(action==='accept'||action==='left'||action==='right'){
        const old=active.value;
        if(action==='left')active.stepDown();else active.stepUp();
        if(active.value!==old){active.dispatchEvent(new Event('input',{bubbles:true}));active.dispatchEvent(new Event('change',{bubbles:true}));}
        return true;
      }
    }
    return false;
  },
});