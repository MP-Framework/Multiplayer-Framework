// MP Framework rank HUD. Messages from client.luau:
//   fmp-rank  {rank:{level,into,need,total,gained,why,up,top}, quiet?, peek?}
//   fmp-daily {daily:{tasks:[{text,have,count,done}], left, cash, xp, streak}}
(() => {
  const $ = (id) => document.getElementById(id);
  const bar = $('bar'), up = $('up'), daily = $('daily');
  const timers = {};
  const n = (v) => Math.max(0, Math.floor(Number(v) || 0));
  const fmt = (v) => n(v).toLocaleString('en-US');

  function hideLater(el, key, ms) {
    clearTimeout(timers[key]);
    timers[key] = setTimeout(() => {
      el.classList.add('out');
      timers[key] = setTimeout(() => { el.hidden = true; el.classList.remove('out'); }, 450);
    }, ms);
  }
  function show(el) { el.classList.remove('out'); el.hidden = false; }

  function rank(r, opts) {
    const level = Math.max(1, n(r.level)), need = Math.max(1, n(r.need)), into = Math.min(n(r.into), need);
    const gained = n(r.gained);
    $('from').firstElementChild.textContent = level;
    $('to').firstElementChild.textContent = r.top ? level : level + 1;
    $('nums').textContent = r.top ? fmt(r.total) + ' XP' : fmt(into) + ' / ' + fmt(need);
    $('why').textContent = typeof r.why === 'string' ? r.why.replace(/^for /, '').slice(0, 40) : '';
    if (opts.quiet) return;
    const fill = $('fill'), gain = $('gainfill');
    const now = r.top ? 100 : (into / need) * 100;
    const before = r.up ? 0 : Math.max(0, ((into - gained) / need) * 100);
    show(bar);
    // Like GTA Online: the new XP shows first, then the bar fills up to it.
    fill.style.transition = 'none'; fill.style.width = before + '%';
    // A rank up starts a new bar: no shrinking from the old one.
    gain.style.transition = r.up ? 'none' : '';
    gain.style.width = now + '%';
    void fill.offsetWidth;
    fill.style.transition = '';
    setTimeout(() => { fill.style.width = now + '%'; }, 420);
    const plus = $('plus');
    if (gained > 0) {
      plus.textContent = '+' + fmt(gained) + ' XP';
      plus.classList.remove('go'); void plus.offsetWidth; plus.classList.add('go');
    }
    hideLater(bar, 'bar', opts.peek ? 4000 : 6000);
    if (r.up) {
      $('upnum').textContent = level;
      show(up);
      hideLater(up, 'up', 4200);
    }
  }

  function card(d) {
    const ul = $('tasks');
    ul.replaceChildren();
    for (const t of Array.isArray(d.tasks) ? d.tasks.slice(0, 5) : []) {
      const li = document.createElement('li');
      if (t.done) li.className = 'done';
      const tick = document.createElement('span'); tick.className = 'tick';
      const text = document.createElement('span'); text.className = 'text'; text.textContent = String(t.text || '').slice(0, 60);
      const num = document.createElement('span'); num.className = 'n'; num.textContent = n(t.have) + '/' + n(t.count);
      const meter = document.createElement('div'); meter.className = 'meter';
      const m = document.createElement('i'); m.style.width = Math.min(100, (n(t.have) / Math.max(1, n(t.count))) * 100) + '%';
      meter.append(m);
      li.append(tick, text, num, meter);
      ul.append(li);
    }
    const left = n(d.left);
    $('left').textContent = 'new in ' + Math.floor(left / 3600) + 'h ' + Math.floor(left % 3600 / 60) + 'm';
    const streak = n(d.streak);
    $('dfoot').textContent = '$' + fmt(d.cash) + ' + ' + fmt(d.xp) + ' XP each · all three: bonus' +
      (streak > 0 ? ' · streak ' + streak + (streak === 1 ? ' day' : ' days') : '');
    show(daily);
    hideLater(daily, 'daily', 10000);
  }

  window.addEventListener('message', ({ data }) => {
    if (!data || typeof data !== 'object') return;
    if (data.type === 'fmp-rank' && data.rank && typeof data.rank === 'object') rank(data.rank, data);
    else if (data.type === 'fmp-daily' && data.daily && typeof data.daily === 'object') card(data.daily);
  });
})();
