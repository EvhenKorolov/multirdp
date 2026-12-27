/* Быстрый переход: набрали пару букв, нажали Enter, открылся стол. */
const { invoke } = window.__TAURI__.core, { listen } = window.__TAURI__.event;
const $ = s => document.querySelector(s), list = $('#list'), input = $('#q');
let data = { profiles: [], groups: [], sets: [], settings: {} }, sessions = new Map(), at = 0, items = [], shots = {};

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
  at = 0; pos = goal = 0; draw();
}
const starts = (i, q) => (i.p ?? i.s).name.toLowerCase().startsWith(q.trim().toLowerCase()) ? 1 : 0;
function draw() {
  document.documentElement.dataset.theme = data.settings.theme === 'light' || data.settings.theme === 'auto' && matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
  const deck = isDeck();
  document.body.classList.toggle('deck', deck); $('#flip').hidden = !deck;
  $('#keys').replaceChildren(el('kbd', '', deck ? '←' : '↑'), ' ', el('kbd', '', deck ? '→' : '↓'), ' выбрать');
  if (deck) list.replaceChildren(...items.map(card));
  else list.replaceChildren(...items.map(({ p, s }, i) => {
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
  if (deck) { mark(); place(); }
}

/* ---------- Колода: барабан или веер ---------- */
const isDeck = () => data.settings.jump_view !== 'list', calm = matchMedia('(prefers-reduced-motion: reduce)');
let pos = 0, goal = 0, frame = 0, drag = null;
/* Карточек много: колода замкнута в круг. Мало: крайняя остаётся крайней. */
const round = () => items.length > 5, wrap = i => ((i % items.length) + items.length) % items.length;
function card({ p, s }, i) {
  const e = el('div', `card3 ${p ? look(sessions.get(p.id)) : 'set'}`), front = el('div', 'face'), back = el('div', 'face back'), pic = el('div', 'pic3', p ? initials(p.name) : '⧉'), cap = el('div', 'cap3'), txt = el('div', 'txt');
  e.setAttribute('role', 'option');
  if (p) { e.dataset.hue = p.hue; e.dataset.id = p.id; if (sessions.has(p.id) && shots[p.id]) picture(pic, shots[p.id]); }
  txt.append(el('b', '', (p ?? s).name), el('span', '', p ? state(p) : `Набор, серверов: ${s.items.length}`));
  cap.append(txt); if (p && MARKS[p.mark]) cap.append(el('i', `tag ${p.mark}`, MARKS[p.mark]));
  front.append(pic, cap);
  const facts = p ? [['Адрес', p.port === 3389 ? p.host : `${p.host}:${p.port}`], ['Логин', p.login || p.user], ['Группа', group(p)], ['Заметки', p.notes]] : [['Серверы', s.items.map(x => data.profiles.find(p => p.id === x.id)?.name).filter(Boolean).join(', ')]];
  const dl = el('dl'); for (const [k, v] of facts) if (v) dl.append(el('dt', '', k), el('dd', '', v));
  back.append(el('b', '', (p ?? s).name), dl);
  e.append(front, back);
  e.onclick = () => { if (drag?.moved) return; if (i === at) run(); else turn(near(i)); };
  return e;
}
const state = p => { const s = sessions.get(p.id); return !s ? p.host : { connected: 'Подключено', connecting: 'Подключение…', waiting: 'Нет связи', password: 'Нужен пароль', stopped: 'Отключено' }[s.phase]; };
const picture = (e, url) => { e.style.backgroundImage = `url(${url})`; e.classList.add('has'); };
/* Ближайший поворот до карточки i. */
const near = i => { if (!round()) return i; const n = items.length; let d = wrap(i - Math.round(goal)); if (d > n / 2) d -= n; return Math.round(goal) + d; };
function turn(to) {
  if (!items.length) return;
  goal = round() ? to : Math.max(0, Math.min(items.length - 1, to));
  at = wrap(goal); list.querySelector('.flip')?.classList.remove('flip'); mark();
  if (!frame) { time = performance.now(); frame = requestAnimationFrame(step); }
}
let time = 0;
function step(now) {
  // Одинаковая скорость при любой частоте экрана.
  const k = calm.matches ? 1 : 1 - Math.exp(-(now - time) / 85); time = now;
  pos += (goal - pos) * k;
  if (Math.abs(goal - pos) < .002) pos = goal;
  place();
  frame = pos === goal || drag?.moved ? 0 : requestAnimationFrame(step);
}
function place() {
  const n = items.length, fan = data.settings.jump_view === 'fan';
  [...list.querySelectorAll('.card3')].forEach((e, i) => {
    let d = i - pos;
    if (round()) d = ((d + n / 2) % n + n) % n - n / 2;
    const far = Math.abs(d), last = fan ? 3.2 : 2;
    e.style.visibility = far > last ? 'hidden' : 'visible';
    e.style.opacity = Math.max(0, Math.min(1, (last - far) * 1.6));
    e.style.zIndex = 100 - Math.round(far * 10);
    e.style.setProperty('--shade', Math.min(.6, far * .3));
    e.style.transform = fan
      ? `translate(${Math.sign(d) * (far < 1 ? far * 200 : 200 + (far - 1) * 95)}px, ${Math.min(far, 4) ** 1.6 * 15}px) rotate(${d * 6}deg) scale(${1 - Math.min(far, 3) * .07})`
      : `translateZ(-536px) rotateY(${d * 40}deg) translateZ(536px)`;
  });
}
list.onwheel = e => { if (!isDeck()) return; e.preventDefault(); if (Math.abs(wheel += e.deltaY || e.deltaX) >= 60) { turn(Math.round(goal) + Math.sign(wheel)); wheel = 0; } };
let wheel = 0;
list.onpointerdown = e => { if (isDeck() && e.button === 0 && items.length) drag = { x: e.clientX, from: pos, moved: false }; };
addEventListener('pointermove', e => {
  if (!drag || !(e.buttons & 1)) return;
  const dx = e.clientX - drag.x;
  if (Math.abs(dx) > 5) drag.moved = true;
  if (!drag.moved) return;
  pos = drag.from - dx / 340; if (!round()) pos = Math.max(-.3, Math.min(items.length - .7, pos));
  goal = pos; place();
});
addEventListener('pointerup', () => { const d = drag; if (!d) return; setTimeout(() => { drag = null; if (d.moved) turn(Math.round(pos)); }); });
function mark() { [...list.querySelectorAll('[role=option]')].forEach((e, i) => { e.classList.toggle('sel', i === at); e.setAttribute('aria-selected', String(i === at)); }); }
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
  else if (isDeck() && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) turn(Math.round(goal) + (e.key === 'ArrowRight' ? 1 : -1));
  else if (isDeck() && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) list.querySelector('.sel')?.classList.toggle('flip', e.key === 'ArrowDown');
  else if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && items.length) { at = (at + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length; mark(); list.children[at].scrollIntoView({ block: 'nearest' }); }
  else return;
  e.preventDefault();
});
addEventListener('contextmenu', e => e.preventDefault());
addEventListener('focus', () => input.focus());

async function load() { data = await invoke('snapshot'); search(); }
(async () => {
  await listen('sessions', ({ payload }) => { const old = JSON.stringify([...sessions].map(([k, s]) => [k, s.phase])); sessions = new Map(payload.map(s => [s.id, s])); if (old !== JSON.stringify([...sessions].map(([k, s]) => [k, s.phase]))) { const keep = at; search(); at = Math.min(keep, Math.max(0, items.length - 1)); pos = goal = at; mark(); if (isDeck()) place(); } });
  await listen('shot', ({ payload: [id, url] }) => { shots[id] = url; const e = [...list.querySelectorAll('.card3')].find(e => e.dataset.id === id); if (e) picture(e.querySelector('.pic3'), url); });
  await listen('jump', () => { input.value = ''; input.focus(); search(); });
  await listen('profiles', load); await listen('learned', load);
  await listen('settings', ({ payload }) => { data.settings = payload; draw(); mark(); });
  shots = await invoke('shots'); await load(); input.focus();
})();
