'use strict';
const $ = id => document.getElementById(id);
const ui = { building: null, model: null, selected: null, filter: 'all', pending: false, visible: [] };
const modeName = mode => mode === 'story' ? 'Story Mode' : mode === 'free' ? 'Free Roam' : 'Multiplayer';
const txt = (id,v) => { $(id).textContent = v || ''; };
const hide = (id,v) => { $(id).hidden = v; };
async function bridge(route, body = {}) {
  const r = await fetch('/' + route, {method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify(body)});
  return r.json();
}
async function action(route, body = {}) {
  if (ui.pending) return;
  ui.pending = true; render();
  try {
    const reply = await bridge(route, body);
    if (reply && reply.error) txt('status', reply.error);
  } catch (_) {
    txt('status','Could not contact SixM. Try again or open Classic view.');
  } finally { ui.pending = false; buttons(); }
}
function active() { return ui.visible.find(s => s.id === ui.selected); }
function buttons() {
  const s = active(), m = ui.model;
  $('join').disabled = ui.pending || !s || !s.compatible || m.joining;
  $('switchMode').disabled = ui.pending;
  $('refresh').disabled = ui.pending || !m || m.reading;
  $('saveName').disabled = ui.pending;
}
function render() {
  const m = ui.model; if (!m) return;
  const q = $('search').value.trim().toLocaleLowerCase();
  ui.visible = m.servers.filter(s => (ui.filter === 'all' || s.mode === ui.filter) &&
    (!q || [s.name, s.description, ...s.tags, modeName(s.mode)].join(' ').toLocaleLowerCase().includes(q)));
  const sort = $('sort').value;
  if (sort === 'name') ui.visible.sort((a,b) => a.name.localeCompare(b.name));
  if (sort === 'players') ui.visible.sort((a,b) => b.players - a.players || a.name.localeCompare(b.name));
  if (!active()) ui.selected = ui.visible[0]?.id || null;
  const list = $('list'), prev = list.scrollTop, focus = document.activeElement?.dataset?.server;
  list.replaceChildren();
  for (const s of ui.visible) {
    const btn = document.createElement('button'); btn.type='button'; btn.dataset.server=s.id;
    btn.className='row' + (s.id===ui.selected?' selected':''); btn.setAttribute('aria-pressed',String(s.id===ui.selected));
    const icon=document.createElement('span'); icon.className='type '+s.mode;icon.textContent=s.mode==='story'?'◇':'◈'; icon.setAttribute('aria-hidden','true');
    const meta=document.createElement('span'), title=document.createElement('strong'), mode=document.createElement('small');
    title.textContent=s.name; mode.textContent=s.compatible?modeName(s.mode):'Different protocol';meta.append(title,mode);
    const count=document.createElement('span');count.className='occupancy';count.textContent=s.players+' / '+s.capacity;
    btn.append(icon,meta,count);
    btn.onclick=()=> {ui.selected=s.id;render();};
    list.append(btn);
  }
  list.scrollTop=prev;
  if (focus) Array.from(list.children).find(b=>b.dataset.server===focus)?.focus({preventScroll:true});
  hide('empty', ui.visible.length!==0);
  txt('emptyTitle',m.reading?'Checking the directory…':m.error&&!m.servers.length?'Directory unavailable':m.servers.length?'No matching servers':'No servers listed');
  txt('emptyCopy',m.reading?'The server list will appear here.':m.error&&!m.servers.length?'Refresh to try again.':m.servers.length?'Try another mode or clear your search.':'Try refreshing in a moment.');
  const s=active();
  txt('serverMode',s?modeName(s.mode):'The directory');
  txt('serverName',s?.name||'Select a server');
  txt('serverDescription',s?.description|| (s?'Choose Join server to see the next step.':'See who’s online, check the mode and choose where to play.'));
  txt('serverStatus',s ? (s.compatible?'Compatible':'Different protocol') : '');
  txt('population',s ? s.players+' / '+s.capacity+' players listed' : '');
  $('fill').style.width=(s&&s.capacity>0?Math.min(100,100*s.players/s.capacity):0)+'%';
  const tags=$('tags');tags.replaceChildren();for(const tag of s?.tags||[]){const t=document.createElement('span');t.textContent=tag;tags.append(t);}
  const switchNeeded = s && s.mode !== 'other' && s.mode!==m.mode;
  const showSwitch=switchNeeded && m.confirm===s.id;
  hide('switchMode', !showSwitch);
  hide('switchHint', !switchNeeded);
  $('join').firstChild.nodeValue=m.joining?'Connecting… ':showSwitch?'Mode switch required ':switchNeeded?'Review mode switch ':'Join server ';
  hide('join', !!showSwitch);
  txt('modeNow',modeName(m.mode));
  txt('status',m.note || (m.error?'Couldn’t refresh the directory. Showing the last list.':m.reading?'Refreshing directory…':ui.visible.length+' of '+(m.total ?? m.servers.length)+' servers'));
  const wasWelcome=!$('welcome').hidden, welcome=!!m.setup;
  hide('directory',welcome); hide('welcome',!welcome);
  if (welcome) {
    txt('welcomeCopy',m.setup.target?'Choose a character name to join '+m.setup.target+'.':'Choose the character name other players will see.');
    $('saveName').firstChild.nodeValue=m.setup.target?'Save name and join ':'Save and continue ';
    if(m.setup.note)txt('status',m.setup.note);
    if(!wasWelcome){$('character').value=m.setup.name || '';$('character').focus();}
  }
  buttons();
}
window.addEventListener('message',({data})=>{
  if (data?.type === 'sixm-directory-park') {
    hide('app',true);
    ui.model=null; ui.building=null; ui.visible=[];
    return;
  }
  if (data?.type === 'sixm-directory-start') {
    ui.building={...data,servers:[]}; return;
  }
  if (data?.type === 'sixm-directory-part') {
    if(!ui.building || !Array.isArray(data.servers)) return;
    ui.building.servers.push(...data.servers);
    if(data.done){ ui.model=ui.building; ui.building=null; hide('app',false); render(); }
    return;
  }
  if (data?.type==='sixm-directory-pad') {
    const c=data.control;
    if(c==='join') {if(ui.model?.setup) $('nameForm').requestSubmit();else if(!$('join').hidden) $('join').click();}
    else if(c==='switch'&&!$('switchMode').hidden) $('switchMode').click();
    else if(c==='refresh') $('refresh').click();
    else if(c==='next'||c==='previous') window.dispatchEvent(new KeyboardEvent('keydown',{key:c==='next'?'ArrowDown':'ArrowUp'}));
    return;
  }
  if(data?.type!=='sixm-directory' || !Array.isArray(data.servers))return;
  ui.model=data; hide('app',false);render();
});
document.querySelectorAll('[data-filter]').forEach(b=>b.onclick=()=>{
  ui.filter=b.dataset.filter;
  document.querySelectorAll('[data-filter]').forEach(x=>x.setAttribute('aria-pressed',String(x===b)));
  render();
});
$('search').oninput=render;$('sort').onchange=render;
$('refresh').onclick=()=>action('refresh');$('native').onclick=()=>action('classic');
$('close').onclick=()=>action('close');$('cancelName').onclick=()=>action('back');
$('join').onclick=()=>{const s=active();if(s)void action('join',{id:s.id});};
$('switchMode').onclick=()=>{const s=active();if(s)void action('switch',{id:s.id});};
$('nameForm').onsubmit=e=>{e.preventDefault();void action('name',{name:$('character').value});};
window.addEventListener('keydown',e=>{
  if(!ui.model||e.repeat)return;
  if(e.key==='Escape'||e.key.toUpperCase()===(ui.model.closeKey || 'F7').toUpperCase()){e.preventDefault();void action(e.key==='Escape'&&ui.model.setup?'back':'close');return;}
  if(ui.model.setup || /INPUT|SELECT|TEXTAREA/.test(e.target.tagName||''))return;
  if(e.key==='ArrowDown'||e.key==='ArrowUp'){
    if(!ui.visible.length)return;
    e.preventDefault();
    const i=ui.visible.findIndex(s=>s.id===ui.selected);
    ui.selected=ui.visible[(i+(e.key==='ArrowDown'?1:-1)+ui.visible.length)%ui.visible.length].id;render();
    Array.from($('list').children).find(b=>b.dataset.server===ui.selected)?.scrollIntoView({block:'nearest'});
  } else if(e.key==='Enter' && e.target.tagName!=='BUTTON' && !$('join').disabled && !$('join').hidden) {
    e.preventDefault();$('join').click();
  }
});
