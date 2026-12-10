'use strict';
const $=id=>document.getElementById(id);
const root=$('roster'),list=$('members'),search=$('search');
const MAX=1024;
let pending=null, newest=0, model=null, closing=false;
function draw(){
  if(!model)return;
  const query=search.value.trim().toLowerCase().replace(/^#/, '');
  const found=model.rows.filter(r=>!query||r.name.toLowerCase().includes(query)||String(r.id).includes(query));
  const previous=list.scrollTop;
  $('total').textContent=model.rows.length;
  $('matches').textContent=query?found.length+' found':'';
  $('mode').textContent=model.mode==='story'?'Story Mode':model.mode==='free'?'Free Roam':'This session';
  $('latency').textContent=Number.isInteger(model.latency)?'Server ping: '+model.latency+' ms':'Live session';
  $('empty').hidden=found.length>0;
  list.hidden=found.length===0;
  const rows=document.createDocumentFragment();
  for(const r of found){
    const item=document.createElement('li'), name=document.createElement('span'), avatar=document.createElement('span'), label=document.createElement('span'), session=document.createElement('span');
    name.className='name';avatar.className='avatar';label.className='label';session.className='session-id';
    avatar.setAttribute('aria-hidden','true');
    avatar.textContent=(Array.from(r.name)[0]||'?').toUpperCase();
    label.textContent=r.name;
    session.textContent='#'+r.id;
    name.append(avatar,label);
    if(r.self){
      item.setAttribute('aria-current','true');const you=document.createElement('span');you.className='you';you.textContent='You';name.append(you);
    }
    item.append(name,session);rows.append(item);
  }
  list.replaceChildren(rows);
  list.scrollTop=previous;
}
function accept(data){
  switch(data?.type){
    case 'sixm-roster-close':
      pending=null;model=null;root.hidden=true;list.replaceChildren();window.SixMPad?.dismiss?.(false);return;
    case 'sixm-roster-start':
      if(!Number.isSafeInteger(data.id)||data.id<=newest||!Number.isInteger(data.total)||data.total<1||data.total>MAX)return;
      newest=data.id;pending={id:data.id,total:data.total,mode:data.mode,latency:data.latency,closeKey:data.closeKey,rows:[]};return;
    case 'sixm-roster-part':
      if(!pending||data.id!==pending.id||data.first!==pending.rows.length+1||!Array.isArray(data.rows)||pending.rows.length+data.rows.length>pending.total)return;
      for(const r of data.rows){
        if(!r||!Number.isSafeInteger(r.id)||r.id<1||typeof r.name!=='string'||r.name.length>80)return;
        pending.rows.push({id:r.id,name:r.name||'Player',self:r.self===true});
      }
      return;
    case 'sixm-roster-commit':
      if(!pending||data.id!==pending.id||pending.rows.length!==pending.total)return;
      const first=root.hidden;
      model=pending;pending=null;
      if(first){search.value='';root.hidden=false;}
      draw();
      if(first){list.scrollTop=0;list.focus();}
  }
}
async function close(){
  if(root.hidden||closing)return;
  closing=true;
  try{const response=await fetch('https://'+GetParentResourceName()+'/roster-close',{method:'POST',headers:{'Content-Type':'application/json'},body:'{}'});await response.json();}
  catch(_){}
  finally{closing=false;}
}
window.addEventListener('message',({data})=>accept(data));
window.addEventListener('keydown',e=>{
  if(root.hidden||e.isComposing||e.repeat)return;
  if((model?.closeKey==null?e.code==='Backquote':e.key.toUpperCase()===model.closeKey)||e.key==='Escape'){e.preventDefault();close();}
});
$('close').addEventListener('click',close);
search.addEventListener('input',()=>{list.scrollTop=0;draw();});
window.SixMPad?.bind(root,{
  back:close,
  preferred:()=>search,
  handle(action,active){
    if(action==='up'||action==='down'){if(!list.hidden){list.focus();list.scrollBy(0,action==='up'?-43:43);}return true;}
    if(action==='left'||action==='right'||action==='page_up'||action==='page_down'){if(!list.hidden){list.focus();list.scrollBy(0,(action==='left'||action==='page_up'?-1:1)*list.clientHeight*.9);}return true;}
    if(action==='secondary'){search.focus();window.SixMPad.openKeyboard(search);return true;}
    if(action==='accept'&&active===list){search.focus();window.SixMPad.openKeyboard(search);return true;}
    return false;
  }
});
