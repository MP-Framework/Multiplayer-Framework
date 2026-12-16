// The rank bar. From client.luau: fmp-rank {rank:{level,into,need,total,gained,up,top}, quiet?, peek?}
// Like GTA Online: ten segments; the XP just earned shows white, then fills blue.
(() => {
  const SEGS = 10;
  const bar = document.getElementById('bar'), track = document.getElementById('track');
  const segs = [];
  for (let i = 0; i < SEGS; i++) {
    const s = document.createElement('div'); s.className = 'seg';
    const gain = document.createElement('b'), fill = document.createElement('i');
    s.append(gain, fill); track.append(s); segs.push({ gain, fill });
  }
  const n = (v) => Math.max(0, Math.floor(Number(v) || 0));
  const fmt = (v) => n(v).toLocaleString('en-US');
  let hideT, goneT, fillT;

  // Sets every segment to a share (0..1) of the bar.
  function paint(key, share) {
    for (let i = 0; i < SEGS; i++) {
      const w = Math.min(1, Math.max(0, share * SEGS - i));
      segs[i][key].style.width = (w * 100) + '%';
    }
  }

  function rank(r, o) {
    const level = Math.max(1, n(r.level)), need = Math.max(1, n(r.need)), into = Math.min(n(r.into), need);
    document.getElementById('from').textContent = level;
    document.getElementById('to').textContent = r.top ? level : level + 1;
    document.getElementById('nums').textContent = r.top ? fmt(r.total) +  ' XP' : fmt(into) + ' / ' + fmt(need) +  ' XP';
    const now = r.top ? 1 : into / need;
    const before = r.up ? 0 : Math.max(0, (into - n(r.gained)) / need);
    if (o.quiet) { paint('fill', now); paint('gain', now); return; }
    clearTimeout(hideT); clearTimeout(goneT); clearTimeout(fillT);
    bar.hidden = false; bar.classList.remove('out');
    paint('fill', before); paint('gain', now);
    // The blue catches up with the white in steps, segment by segment.
    const start = performance.now(), ms = 900;
    const step = (t) => {
      const k = Math.min(1, (t - start) / ms);
      paint('fill', before + (now - before) * (1 - Math.pow(1 - k, 3)));
      if (k < 1) fillT = requestAnimationFrame(step);
    };
    fillT = setTimeout(() => requestAnimationFrame(step), 500);
    hideT = setTimeout(() => { bar.classList.add('out'); goneT = setTimeout(() => { bar.hidden = true; }, 320); }, o.peek ? 3500 : 5000);
  }

  window.addEventListener('message', ({ data }) => {
    if (data && data.type === 'fmp-rank' && data.rank && typeof data.rank === 'object') rank(data.rank, data);
  });
})();
