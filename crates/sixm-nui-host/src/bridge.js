// Trusted bootstrap, inserted by the browser host before resource code.
(() => {
'use strict';
const name = __RESOURCE_NAME__, origin = __RESOURCE_ORIGIN__;
if (window.top !== window || location.origin !== origin) return;
const rawFetch = window.fetch.bind(window), pending = new Map(); let next = 1;
Object.defineProperty(window, 'GetParentResourceName', {value: () => name});
Object.defineProperty(window, '__sixmReply', {value: (id, data) => {
  const p = pending.get(id); if (!p) return;
  pending.delete(id);clearTimeout(p.timer);
  p.resolve(new Response(JSON.stringify(data), {status:200,headers:{'Content-Type':'application/json'}}));
}});
window.fetch = async function(input, init) {
  const r = new Request(input,init), u = new URL(r.url);
  if (r.method !== 'POST' || (u.origin !== origin && u.origin !== 'https://'+name.toLowerCase())) return rawFetch(r);
  const route = u.pathname.slice(1);
  if (!/^[a-z0-9_.-]{1,96}$/i.test(route) || route === '.' || route === '..' || u.search || u.hash) throw new TypeError('Invalid NUI callback route');
  if (pending.size >= 64) throw new Error('Too many pending callbacks');
  const body = await r.text();if(new TextEncoder().encode(body).byteLength > 32768) throw new Error('NUI callback too large');
  const data = body ? JSON.parse(body) : {}, id = next++;
  return new Promise((resolve,reject)=>{
    const timer=setTimeout(()=>{pending.delete(id);reject(new Error('NUI callback timed out'));},15000);
    pending.set(id,{resolve,reject,timer});
    try {window.ipc.postMessage(JSON.stringify({id,route,data}));}
    catch(error){clearTimeout(timer);pending.delete(id);reject(error);}
  });
};
})();