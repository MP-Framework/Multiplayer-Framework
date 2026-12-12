(() => {
'use strict';
const $=id=>document.getElementById(id), root=$('rebinds'), body=$('bindRows'), status=$('bindStatus');
let model=null,draft=[],saved=[],pending=false,epoch=0,voiceSaved=null,section='voice';
// The talk key as shown in hints, from what is saved (not from an unsaved choice).
function showTalk(){
  const row=saved.find(r=>r.id==='talk');if(!row)return;
  const named=(list,id)=>list.find(x=>x[0]===id)?.[1]||'Unbound';
  const name=row.key||!row.pad?named(keysFor(row),row.key):named(model.pads,row.pad);
  document.querySelectorAll('[data-talk-key]').forEach(el=>{el.textContent=name;});
}
const keysFor=row=>model.holdKeys?.[row.id]||model.keys;
const voiceFields=['voiceEnabled','voiceNoise','voiceMic','voiceOutput'];
function fill(id,min,max,defaultValue){
  const picker=$(id);picker.replaceChildren();
  for(let n=min;n<=max;n+=25){
    const option=document.createElement('option');option.value=n;option.textContent=n+'%'+(n===defaultValue?' (default)':'');
    picker.append(option);
  }
}
const voiceSnapshot=()=>({enabled:$('voiceEnabled').value==='on',noiseSuppression:$('voiceNoise').value==='on',mic:Number($('voiceMic').value),output:Number($('voiceOutput').value)});
const voiceDirty=()=>!!voiceSaved&&Object.entries(voiceSnapshot()).some(([key,value])=>value!==voiceSaved[key]);
function loadVoice(p){
  $('voiceEnabled').value=p.enabled?'on':'off';$('voiceNoise').value=p.noiseSuppression===false?'off':'on';$('voiceMic').value=p.mic;$('voiceOutput').value=p.output;
}
function selectSection(next){
  section=next;
  for(const [key,button,panel] of [['voice','voiceTab','voicePanel'],['controls','controlsTab','controlsPanel']]){
    $(button).setAttribute('aria-pressed',String(next===key));$(panel).hidden=next!==key;
  }
  text(next==='voice'?'Voice settings are saved on this PC.':'Choose a key or button, then save.');
  buttons();
}
const snapshot=()=>draft.map(r=>({id:r.id,key:r.key,pad:r.pad}));
const dirty=()=>JSON.stringify(snapshot())!==JSON.stringify(saved);
function text(message){status.textContent=message;}
function buttons(){ $('bindSave').disabled=pending||!dirty();$('bindReset').disabled=pending;$('voiceSave').disabled=pending||!voiceDirty();$('voiceReset').disabled=pending||!voiceSaved;$('voiceTab').disabled=!voiceSaved||pending;$('controlsTab').disabled=pending;for(const id of voiceFields)$(id).disabled=pending||!voiceSaved; }
function draw(){
  body.replaceChildren();let group;
  for(const row of draft){
    if(group!==row.group){group=row.group;const heading=document.createElement('h2');heading.textContent=group;body.append(heading);}
    const line=document.createElement('div');line.className='bindRow';
    const label=document.createElement('label');label.textContent=row.label;label.htmlFor='key-'+row.id;line.append(label);
    for(const [field,list,caption] of [['key',keysFor(row),'Keyboard'],['pad',model.pads,'Controller']]){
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
  if(await request('bindings-save',{rows:payload})){saved=payload;showTalk();text('Bindings saved on this PC.');buttons();}
};
$('bindReset').onclick=()=>{
  for(const r of draft){r.key=r.defaultKey;r.pad=r.defaultPad;}
  draw();$('bindReset').focus();text('Defaults selected. Save to apply them.');
};
function close(){void request('close');}
$('bindCancel').onclick=close;$('settingsClose').onclick=close;
$('voiceTab').onclick=()=>selectSection('voice');$('controlsTab').onclick=()=>selectSection('controls');
for(const id of voiceFields)$(id).onchange=()=>{text('Unsaved voice settings');buttons();};
$('talkChange').onclick=()=>{
  selectSection('controls');
  const picker=$('key-talk');picker?.focus();picker?.scrollIntoView({block:'center'});
};
$('voiceSave').onclick=async()=>{
  if(!voiceDirty())return;
  const payload=voiceSnapshot();
  if(await request('voice-save',payload)){voiceSaved=payload;text('Voice settings saved.');buttons();}
};
$('voiceReset').onclick=()=>{loadVoice(model.voice.defaults);text('Defaults selected. Save to apply them.');buttons();};
window.addEventListener('keydown',e=>{
  if(root.hidden||e.isComposing||e.key!=='Escape')return;
  e.preventDefault();e.stopImmediatePropagation();if(!e.repeat)close();
},true);
window.SixMPad?.bind(root,{
  preferred:()=>$(section==='voice'?'voiceTab':'controlsTab'),back:close,
  handle(action,active){
    const tabs=[$('voiceTab'),$('controlsTab'),$('settingsClose')].filter(el=>!el.disabled);
    if(tabs.includes(active)&&(action==='left'||action==='right')){
      tabs[(tabs.indexOf(active)+(action==='right'?1:tabs.length-1))%tabs.length]?.focus();
      return true;
    }
    if(section==='voice'){
      const fields=[$('talkChange'),...voiceFields.map($),$('voiceReset'),$('voiceSave')].filter(el=>!el.disabled);
      if(action==='up'||action==='down'){
        const i=fields.indexOf(active);
        if(i<0){if(action==='down')fields[0]?.focus();}
        else if(i===0&&action==='up')$('voiceTab').focus();
        else fields[i+(action==='down'?1:-1)]?.focus();
        return true;
      }
      if(active?.tagName==='SELECT'&&(action==='left'||action==='right')){
        const i=Math.min(active.options.length-1,Math.max(0,active.selectedIndex+(action==='right'?1:-1)));
        if(i!==active.selectedIndex){active.selectedIndex=i;active.dispatchEvent(new Event('change'));}
        return true;
      }
      if(action==='secondary'&&!$('voiceSave').disabled){$('voiceSave').click();return true;}
      return false;
    }
    if(action==='up'||action==='down'){
      const select=[...body.querySelectorAll('select')],i=select.indexOf(active);
      if(i<0){if(action==='down')select[0]?.focus();}else if(i<2&&action==='up')$('controlsTab').focus();else if(i+(action==='down'?2:-2)>=select.length)$('bindCancel').focus();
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
    voiceSaved=data.voice?.current||null;
    if(voiceSaved){fill('voiceMic',50,400,data.voice.defaults.mic);fill('voiceOutput',0,200,data.voice.defaults.output);loadVoice(voiceSaved);}
    showTalk();draw();body.scrollTop=0;selectSection(voiceSaved&&!data.controlsFirst?'voice':'controls');
    $(section==='voice'?'voiceTab':'controlsTab').focus();
  },
  hide(){model=null;draft=[];saved=[];voiceSaved=null;pending=false;epoch++;body.replaceChildren();},
})});
})();