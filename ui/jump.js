/* Быстрый переход: набрали пару букв, нажали Enter, открылся стол. */
const { invoke } = window.__TAURI__.core, { listen } = window.__TAURI__.event;
const $ = s => document.querySelector(s), list = $('#list'), input = $('#q');
let data = { profiles: [], groups: [], sets: [], settings: {} }, sessions = new Map(), at = 0, items = [];

const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
const initials = name => { const w = name.trim().split(/[\s._&,()-]+/).filter(Boolean); return ((w[0]?.[0] ?? '?') + (w[1]?.[0] ?? w[0]?.[1] ?? '')).toUpperCase(); };
const look = s => !s ? '' : { connected: 'on', connecting: 'busy', waiting: 'busy', password: 'bad', stopped: 'bad' }[s.phase];
const group = p => data.groups.find(g => g.id === p.group)?.name;

function search() {
  const q = input.value, first = p => sessions.has(p.id) ? 0 : p.favorite ? 1 : 2;
  const servers = data.profiles.filter(p => fits(q, [p.name, p.host, p.login, group(p), p.notes])).sort((a, b) => first(a) - first(b));
  const sets = data.sets.filter(s => fits(q, [s.name, 'набор']));
  items = [...servers.map(p => ({ p })), ...sets.map(s => ({ s }))];
  // Набор впереди, только когда искали именно его.
  if (q.trim()) items.sort((a, b) => starts(b, q) - starts(a, q));
  at = 0; draw();
}
const starts = (i, q) => (i.p ?? i.s).name.toLowerCase().startsWith(q.trim().toLowerCase()) ? 1 : 0;
function draw() {
  document.documentElement.dataset.theme = data.settings.theme === 'light' || data.settings.theme === 'auto' && matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
  list.replaceChildren(...items.map(({ p, s }, i) => {
    const row = el('div', `item ${p ? look(sessions.get(p.id)) : ''} ${i === at ? 'sel' : ''}`), txt = el('div', 'txt');
    row.setAttribute('role', 'option'); row.setAttribute('aria-selected', String(i === at));
    if (p) row.dataset.hue = p.hue;
    row.onmousemove = () => { if (at !== i) { at = i; mark(); } };
    row.onclick = () => { at = i; run(); };
    txt.append(el('b', '', (p ?? s).name), el('span', '', p ? [sessions.get(p.id)?.phase === 'connected' ? 'Подключено' : p.host, group(p)].filter(Boolean).join(' · ') : s.items.map(x => data.profiles.find(p => p.id === x.id)?.name).filter(Boolean).join(', ')));
    row.append(el('div', 'ico', p ? initials(p.name) : '⧉'), txt);
    if (p && MARKS[p.mark]) row.append(el('i', `tag ${p.mark}`, MARKS[p.mark]));
    if (s) row.append(el('i', 'tag', 'Набор'));
    return row;
  }));
  if (!items.length) list.append(el('p', '', data.profiles.length ? 'Ничего не нашлось' : 'Подключений пока нет'));
  list.scrollTop = 0;
}
function mark() { [...list.children].forEach((e, i) => { e.classList.toggle('sel', i === at); e.setAttribute('aria-selected', String(i === at)); }); }
function run() {
  const it = items[at];
  if (!it) return;
  invoke('hide');
  it.p ? invoke('go', { id: it.p.id }) : invoke('go_set', { id: it.s.id });
}
input.oninput = search;
addEventListener('keydown', e => {
  if (e.key === 'Escape') invoke('hide');
  else if (e.key === 'Enter') run();
  else if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && items.length) { at = (at + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length; mark(); list.children[at].scrollIntoView({ block: 'nearest' }); }
  else return;
  e.preventDefault();
});
addEventListener('contextmenu', e => e.preventDefault());
addEventListener('focus', () => input.focus());

async function load() { data = await invoke('snapshot'); search(); }
(async () => {
  await listen('sessions', ({ payload }) => { const old = JSON.stringify([...sessions].map(([k, s]) => [k, s.phase])); sessions = new Map(payload.map(s => [s.id, s])); if (old !== JSON.stringify([...sessions].map(([k, s]) => [k, s.phase]))) { const keep = at; search(); at = Math.min(keep, Math.max(0, items.length - 1)); mark(); } });
  await listen('jump', () => { input.value = ''; input.focus(); search(); });
  await listen('profiles', load); await listen('learned', load);
  await listen('settings', ({ payload }) => { data.settings = payload; draw(); });
  await load(); await invoke('shots'); input.focus();
})();
