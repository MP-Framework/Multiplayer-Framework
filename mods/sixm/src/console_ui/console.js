'use strict';
const by=id=>document.getElementById(id);
const tones={text:'#f8eef2',heading:'#fff5d6',dim:'#c1b7c8',value:'#badfff',good:'#9dedc8',warn:'#ffda92',accent:'#ffac96'};
let previousRows=null;
function bottom(){const output=by('output');output.scrollTop=output.scrollHeight;}
window.addEventListener('resize',bottom);
window.addEventListener('message',({data})=>{
  if(data?.type!=='sixm-console-frame'||!Array.isArray(data.rows))return;
  const screen=by('screen'),output=by('output');
  screen.hidden=false;
  const next=JSON.stringify(data.rows);
  if(next!==previousRows){
    const stack=document.createElement('div');stack.className='stack';
    for(const row of data.rows.slice(-40)){
      const item=document.createElement('div');item.className='row';
      for(const piece of Array.isArray(row)?row:[]){
        if(typeof piece?.text!=='string')continue;
        const span=document.createElement('span');span.textContent=piece.text;
        if(Object.hasOwn(tones,piece.tone))span.style.color=tones[piece.tone];
        else if(Array.isArray(piece.tone)&&piece.tone.length===3&&piece.tone.every(x=>Number.isInteger(x)&&x>=0&&x<=255))span.style.color='rgb('+piece.tone.join(',')+')';
        item.append(span);
      }
      stack.append(item);
    }
    output.replaceChildren(stack);previousRows=next;
  }
  by('typed').textContent=typeof data.input==='string'?data.input:'';
  by('close-key').textContent=typeof data.closeKey==='string'?data.closeKey:'F8';
  by('scroll').hidden=!data.scroll;by('scroll').textContent=data.scroll?'Scrolled back '+data.scroll+' lines':'';
  by('hint').hidden=!!data.input;bottom();
});