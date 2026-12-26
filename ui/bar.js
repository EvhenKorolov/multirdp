const { invoke } = window.__TAURI__.core;
let id = '';
window.__TAURI__.event.listen('bar', ({ payload }) => { id = payload[0]; document.querySelector('b').textContent = payload[1]; document.querySelector('[data-do=screen]').hidden = payload[2] < 2; const t = document.querySelector('.tag'); t.hidden = !MARKS[payload[3]]; t.className = `tag ${payload[3]}`; t.textContent = MARKS[payload[3]] ?? ''; });
document.querySelectorAll('button').forEach(b => b.onclick = () => invoke('bar', { id, what: b.dataset.do }));
const theme = ({ theme: t }) => { document.documentElement.dataset.theme = t === 'auto' ? (matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark') : t; };
window.__TAURI__.event.listen('settings', ({ payload }) => theme(payload));
invoke('snapshot').then(s => theme(s.settings));
