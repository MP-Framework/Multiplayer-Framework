// The rank bar. From client.luau:
//   online-rank {rank:{level,into,need,total,gained,why,up,top}, quiet?, peek?}
// The XP just earned shows light blue first, then the white fills up to it.
(() => {
  const SEGS = 12;
  const $ = (id) => document.getElementById(id);
  const bar = $('bar'), chev = $('chev');
  const segs = [];
  for (let i = 0; i < SEGS; i++) {
    const s = document.createElement('i'), gain = document.createElement('u'), fill = document.createElement('b');
    s.append(gain, fill); chev.append(s); segs.push({ gain, fill });
  }
  const n = (v) => Math.max(0, Math.floor(Number(v) || 0));
  const fmt = (v) => n(v).toLocaleString('en-US');
  let hideT, goneT, waitT, frame;

  function paint(key, share) {
    for (let i = 0; i < SEGS; i++) segs[i][key].style.width = Math.min(1, Math.max(0, share * SEGS - i)) * 100 + '%';
  }

  function show(r, o) {
    const level = Math.max(1, n(r.level)), need = Math.max(1, n(r.need)), into = Math.min(n(r.into), need);
    $('from').textContent = level;
    $('to').textContent = r.top ? '' : level + 1;
    $('nums').textContent = r.top ? fmt(r.total) + ' XP' : fmt(into) + ' / ' + fmt(need);
    const gained = n(r.gained);
    const why = typeof r.why === 'string' ? r.why.replace(/^for /, '').slice(0, 32) : '';
    $('why').textContent = gained > 0 ? '+' + fmt(gained) + ' XP' + (why ? ' · ' + why : '') : '';
    const now = r.top ? 1 : into / need;
    if (o.quiet) { paint('fill', now); paint('gain', now); return; }
    const before = r.up ? 0 : Math.max(0, (into - gained) / need);
    clearTimeout(hideT); clearTimeout(goneT); clearTimeout(waitT); cancelAnimationFrame(frame);
    bar.hidden = false; bar.classList.remove('out');
    paint('fill', before); paint('gain', now);
    waitT = setTimeout(() => {
      const start = performance.now();
      const step = (t) => {
        const k = Math.min(1, (t - start) / 900);
        paint('fill', before + (now - before) * (1 - Math.pow(1 - k, 3)));
        if (k < 1) frame = requestAnimationFrame(step);
      };
      frame = requestAnimationFrame(step);
    }, 500);
    hideT = setTimeout(() => {
      bar.classList.add('out');
      goneT = setTimeout(() => { bar.hidden = true; }, 320);
    }, o.peek ? 3500 : 5500);
  }

  window.addEventListener('message', ({ data }) => {
    if (data && data.type === 'online-rank' && data.rank && typeof data.rank === 'object') show(data.rank, data);
  });
})();
