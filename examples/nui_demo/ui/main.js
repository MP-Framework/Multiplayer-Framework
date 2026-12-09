'use strict';

const panel = document.querySelector('#panel');
const input = document.querySelector('#phrase');
const status = document.querySelector('#status');

async function callback(name, data = {}) {
  const result = await fetch('/' + name, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(data),
  });
  if (!result.ok) throw new Error('Callback failed (' + result.status + ').');
  return result.json();
}

window.addEventListener('message', ({ data }) => {
  if (data?.action === 'open') {
    panel.hidden = false;
    status.textContent = data.status || '';
    input.focus();
  } else if (data?.action === 'close') {
    panel.hidden = true;
  }
});

document.querySelector('#form').addEventListener('submit', async (event) => {
  event.preventDefault();
  try {
    const reply = await callback('echo', { value: input.value });
    status.textContent = reply.ok ? 'Luau replied: ' + reply.value : reply.error;
  } catch (error) {
    status.textContent = error.message;
  }
});

async function close() {
  try { await callback('close'); } catch (error) { status.textContent = error.message; }
}
document.querySelector('#close').addEventListener('click', close);
window.addEventListener('keydown', (event) => {
  if (event.key === 'Escape' && !panel.hidden) { event.preventDefault(); void close(); }
});
