const { invoke } = window.__TAURI__.core, { listen } = window.__TAURI__.event;
const win = window.__TAURI__.window.getCurrentWindow();
const $ = s => document.querySelector(s);

let profiles = [], groups = [], sets = [], spots = {}, jumpReady = true, settings = {}, page = '', full = false, view = ''; // view: '', 'about' или 'settings', когда не выбрано подключение
let version = '', reach = {}, query = '', hasVpn = false, screens = [];
const sessions = new Map(), shots = new Map();

const ICONS = {
  deck: 'M8 6h8v12H8zM4 8v8M20 8v8', gear: 'M4 7h9M19 7h1M4 17h1M11 17h9M13 7a3 3 0 1 0 6 0 3 3 0 0 0-6 0M5 17a3 3 0 1 0 6 0 3 3 0 0 0-6 0', look: 'M12 4a8 8 0 1 0 0 16zM12 4a8 8 0 0 1 0 16', key: 'M4 15a4 4 0 1 0 8 0 4 4 0 0 0-8 0M11 12l8-8M16 7l3 3', bell: 'M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 21h4', wid: 'M4 5h16v14H4zM13 5v14M13 11h7', keys: 'M3 7h18v10H3zM7 11h.01M11 11h.01M15 11h.01M8 14h8', copy: 'M12 4v11M8 11l4 4 4-4M5 19h14',
  all: 'M5 5l7 7-7 7M12 5l7 7-7 7', fold: 'M6 9l6 6 6-6', home: 'M4 5h7v6H4zM13 5h7v6h-7zM4 13h7v6H4zM13 13h7v6h-7z', desk: 'M3 5h18v11H3zM9 20h6M12 16v4', edit: 'M4 20l1-4L16 5l3 3L8 19zM14 7l3 3',
  tiles: 'M4 5h7v14H4zM13 5h7v6h-7zM13 13h7v6h-7z', pop: 'M13 5h6v6M19 5l-8 8M17 14v5H5V7h5', full: 'M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5',
  star: 'M12 4l2.500 5.100 5.500.8-4 3.900.9 5.500-4.900-2.600-4.900 2.600.9-5.500-4-3.900 5.500-.8z', pin: 'M9 4h6l-1 6 3 3H7l3-3zM12 13v7', plus: 'M12 5v14M5 12h14', set: 'M8 4h12v9H8zM4 9v11h12v-3', rows: 'M4 7h16M4 12h16M4 17h16', cards: 'M4 5h7v6H4zM13 5h7v6h-7zM4 13h7v6H4zM13 13h7v6h-7z',
  screen: 'M3 5h11v8H3zM8.500 13v4M6 17h5M17 9h4v8h-7M18 13l3-4-3-4', type: 'M5 6h14M12 6v13M9 19h6', keys: 'M3 7h18v10H3zM7 14h10M7 10.500h.01M11 10.500h.01M15 10.500h.01', off: 'M12 4v8M6.600 7.500a8 8 0 1 0 10.800 0', x: 'M6 6l12 12M18 6L6 18',
};

/* Создаёт элемент. Текст всегда попадает в textContent, поэтому имена не станут разметкой. */
function h(tag, props = {}, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k.startsWith('on')) e[k] = v;
    else if (v === true) e.setAttribute(k, '');
    else if (v !== false && v != null) e.setAttribute(k, v);
  }
  e.append(...kids.flat().filter(k => k != null && k !== false));
  return e;
}
function icon(name) {
  const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg'), p = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  s.setAttribute('viewBox', '0 0 24 24'); p.setAttribute('d', ICONS[name]); s.append(p);
  return s;
}
const tool = (name, title, onclick, pressed) => h('button', { class: 'icon', title, 'aria-label': title, 'aria-pressed': pressed, onclick: e => { e.stopPropagation(); onclick(); } }, icon(name));

const tag = p => MARKS[p?.mark] && h('i', { class: `tag ${p.mark}` }, MARKS[p.mark]);
/* Подозрительное в настройках подключения: чужой адрес легко принять за свой. */
function doubt(p) {
  if (/^\d+\.\d+\.\d+\.\d+$/.test(p.name) && p.name !== p.host) return `Адрес не совпадает с названием: ${p.host}`;
  const twin = profiles.find(x => x.id !== p.id && x.host.toLowerCase() === p.host.toLowerCase() && x.port === p.port && (x.login ?? x.user) === (p.login ?? p.user));
  return twin ? `Тот же адрес и логин, что у «${twin.name}»` : '';
}
const find = id => profiles.find(p => p.id === id);
/* Стол живёт в своём окне. Пароль и ошибки показывает главное. */
const away = s => !!s?.detached && !['password', 'stopped'].includes(s.phase);
const members = id => profiles.filter(p => p.group === id);
const stars = () => profiles.filter(p => p.favorite), own = id => members(id).filter(p => !p.favorite);
const loose = () => profiles.filter(p => !p.favorite && !groups.some(g => g.id === p.group));
const opened = () => profiles.filter(p => sessions.has(p.id));
const initials = name => { const w = name.trim().split(/[\s._&,()-]+/).filter(Boolean); return ((w[0]?.[0] ?? '?') + (w[1]?.[0] ?? w[0]?.[1] ?? '')).toUpperCase(); };
const look = s => !s ? '' : { connected: 'on', connecting: 'busy', waiting: 'busy', password: 'bad', stopped: 'bad' }[s.phase];
const plural = (n, a, b, c) => n % 10 === 1 && n % 100 !== 11 ? a : n % 10 >= 2 && n % 10 <= 4 && (n % 100 < 12 || n % 100 > 14) ? b : c;
const left = s => Math.max(1, Math.ceil((s.retryAt - Date.now()) / 1000));

function label(p) {
  const s = sessions.get(p.id);
  if (!s) return (p.port === 3389 ? p.host : `${p.host}:${p.port}`) + (reach[p.id] === false ? ', не отвечает' : '');
  if (s.phase === 'connected') return 'Подключено' + (s.rtt > 0 ? `, ${s.rtt} мс` : '') + (s.detached ? ', в своём окне' : '');
  if (s.phase === 'waiting') return `Нет связи, повтор через ${left(s)} с`;
  if (s.phase === 'connecting') return s.attempt ? 'Переподключение…' : 'Подключение…';
  return s.phase === 'password' ? 'Нужен пароль' : s.note || 'Отключено';
}

/* `top`: поверх рабочего стола страницу не видно, поэтому пишем в заголовке окна. */
function toast(text, top = false) {
  const t = $('#toast'); t.textContent = text; t.hidden = false; t.classList.toggle('top', top);
  clearTimeout(toast.t); toast.t = setTimeout(() => t.hidden = true, 5000);
}
const call = (cmd, args) => invoke(cmd, args).catch(e => { toast(String(e)); throw e; });

/* ---------- Действия ---------- */
function select(id) {
  // Главное окно остаётся как есть, а вперёд выходит окно стола.
  if (away(sessions.get(id))) return act(id, 'focus');
  page = id; view = '';
  render();
  if (!id) return;
  if (!sessions.has(id)) open(id); else invoke('act', { id, what: 'focus' });
}
function open(id) {
  // Показываем подключение сразу, не дожидаясь ответа движка.
  if (!sessions.has(id)) sessions.set(id, { id, phase: 'connecting', note: '', attempt: 0 });
  render();
  call('open', { id }).then(() => { if (page === id) invoke('act', { id, what: 'focus' }); });
}
function close(id) {
  const list = opened(), at = list.findIndex(p => p.id === id);
  sessions.delete(id); shots.delete(id);
  if (page === id) page = (list[at + 1] ?? list[at - 1])?.id ?? '';
  call('close', { id });
  render();
}
/* Подключает всю группу и показывает первый стол из неё. */
function openGroup(id) {
  const list = members(id);
  if (!list.length) return toast('В группе пока нет подключений');
  if (find(page)?.group !== id) select((list.find(p => !sessions.has(p.id)) ?? list[0]).id);
  for (const p of list) if (!sessions.has(p.id)) open(p.id);
}
/* Открывает набор: каждый стол на своём мониторе или в этом окне. */
async function openSet(s) {
  screens = await invoke('screens');
  const list = s.items.filter(i => find(i.id)), there = i => i.screen && !find(i.id).multimon && screens.some(x => x.name === i.screen);
  const lost = list.filter(i => i.screen && !screens.some(x => x.name === i.screen));
  const inner = list.filter(i => !there(i)), out = new Set(inner.filter(i => sessions.get(i.id)?.detached).map(i => i.id));
  // Эти столы сейчас вернутся в окно программы.
  for (const id of out) sessions.get(id).detached = false;
  page = inner[0]?.id ?? ''; view = '';
  for (const { id } of list) if (!sessions.has(id)) sessions.set(id, { id, phase: 'connecting', note: '', attempt: 0, fresh: true });
  render();
  openSet.busy = true;
  for (const i of list) {
    const s = sessions.get(i.id);
    if (!s || s.fresh || ['password', 'stopped'].includes(s.phase)) await call('open', { id: i.id }).catch(() => {});
    if (there(i)) await invoke('to_screen', { id: i.id, screen: i.screen });
    else if (out.has(i.id) || spots[i.id]) await act(i.id, 'attach');
  }
  openSet.busy = false;
  if (page) act(page, 'focus');
  if (lost.length) toast(`Нет нужного монитора, открываю в программе: ${lost.map(i => find(i.id)?.name).join(', ')}`);
}
const closeGroup = id => { for (const p of members(id)) if (sessions.has(p.id)) close(p.id); };
/* Два монитора: сразу на другой. Больше: спрашиваем, на какой. */
async function toScreen(id) {
  screens = await invoke('screens');
  if (screens.length < 3) return invoke('to_screen', { id, step: 1 });
  const x0 = Math.min(...screens.map(s => s.x)), y0 = Math.min(...screens.map(s => s.y)), w = Math.max(...screens.map(s => s.x + s.w)) - x0, hh = Math.max(...screens.map(s => s.y + s.h)) - y0, pc = v => `${v * 100}%`;
  const map = $('#map'); map.style.aspectRatio = `${w} / ${hh}`;
  map.replaceChildren(...screens.map((s, i) => {
    const b = h('button', { type: 'button', onclick: () => { $('#where').close(); invoke('to_screen', { id, screen: s.name }); } }, h('b', {}, i + 1), h('small', {}, s.here ? 'Здесь программа' : `${s.w}×${s.h}`));
    Object.assign(b.style, { left: pc((s.x - x0) / w), top: pc((s.y - y0) / hh), width: pc(s.w / w), height: pc(s.h / hh) });
    return b;
  }));
  dialog($('#where'));
}
/* Подключение отпустили за пределами окна: открываем его на том мониторе. */
async function dropOut(id) {
  const screen = await invoke('dropped');
  if (!screen || !find(id)) return;
  if (!sessions.has(id)) { sessions.set(id, { id, phase: 'connecting', note: '', attempt: 0 }); render(); await call('open', { id }); }
  invoke('to_screen', { id, screen });
}
const act = (id, what) => invoke('act', { id, what });
function setFull(on) {
  if (on && !page) return;
  // Стол на всех мониторах разворачивается своим окном, наше столько не займёт.
  if (on && sessions.get(page)?.multi && sessions.get(page).phase === 'connected') return act(page, 'span');
  full = on;
  document.body.classList.toggle('full', on);
  document.body.classList.remove('reveal');
  invoke('fullscreen', { on });
  render();
}
function setTiles(on) { settings.tiles = on; saveSettings(); render(); }
const saveSettings = () => call('save_settings', { settings });

/* ---------- Отрисовка ---------- */
function render() {
  if (page && !find(page)) page = '';
  // Стол ушёл в своё окно: показываем соседний, а если его нет, обзор.
  if (page && away(sessions.get(page))) page = opened().find(p => !away(sessions.get(p.id)))?.id ?? '';
  if (full && !page) return setFull(false);
  document.body.classList.toggle('pin', full && settings.bar_pin);
  document.body.classList.toggle('rail', settings.rail);
  renderNav(); renderBar();
  $('#page').hidden = !!page; $('#stage').hidden = !page;
  $('#info').classList.toggle('sel', view === 'about' && !page); $('#prefs').classList.toggle('sel', view === 'settings' && !page); $('#log').classList.toggle('sel', view === 'journal' && !page);
  page ? renderStage() : view === 'about' ? renderAbout() : view === 'settings' ? renderSettings() : view === 'journal' ? renderJournal() : renderHome();
  sync();
}

function renderNav() {
  const item = p => {
    const e = h('div', { class: `item ${look(sessions.get(p.id))} ${page === p.id ? 'sel' : ''}`, 'data-hue': p.hue, 'data-id': p.id, tabindex: 0, role: 'button', draggable: 'true', 'data-mark': p.mark || null, title: [settings.rail && `${p.name}\n${label(p)}`, MARKS[p.mark], p.notes].filter(Boolean).join('\n') || null,
      onclick: () => select(p.id), onkeydown: e => { if (e.key === 'Enter' && e.target === e.currentTarget) select(p.id); },
      ondragstart: e => { e.dataTransfer.setData('application/x-multirdp', p.id); e.dataTransfer.effectAllowed = 'move'; renderNav.drag = p.id; },
      ondragend: e => { const out = e.dataTransfer.dropEffect === 'none'; renderNav.drag = null; render(); if (out) dropOut(p.id); },
      ondragover: e => { if (renderNav.drag) { e.preventDefault(); e.currentTarget.classList.add('drop'); } }, ondragleave: e => e.currentTarget.classList.remove('drop'),
      ondrop: e => { e.preventDefault(); move(renderNav.drag, p.id); },
    }, h('div', { class: 'ico' }, initials(p.name)), h('div', { class: 'txt' }, h('b', {}, p.name), h('span', { 'data-label': p.id }, label(p))),
      away(sessions.get(p.id)) ? tool('pop', 'Вернуть в это окно', () => act(p.id, 'attach')) : tool('edit', 'Изменить', () => edit(p)), sessions.has(p.id) && tool('off', 'Отключить', () => close(p.id)));
    return e;
  };
  if (renderNav.drag) return;
  $('#nav').replaceChildren(
    h('div', { class: `item home ${page || view ? '' : 'sel'}`, tabindex: 0, role: 'button', onclick: () => select(''), onkeydown: e => { if (e.key === 'Enter') select(''); }, title: settings.rail ? 'Обзор' : null }, h('div', { class: 'ico' }, icon('home')), h('div', { class: 'txt' }, h('b', {}, 'Обзор'))),
    h('div', { class: 'sep' }), ...(stars().length ? [h('div', { class: 'gr fav' }, icon('star'), h('b', {}, 'Избранное')), ...stars().map(item), loose().length > 0 && h('div', { class: 'sep' })].filter(Boolean) : []), ...loose().map(item), ...groups.flatMap(g => [heading(g), ...(g.closed && !settings.rail ? [] : own(g.id).map(item))]));
}
function heading(g) {
  const list = members(g.id), on = list.filter(p => sessions.has(p.id)).length;
  const flip = () => { g.closed = !g.closed; saveGroup(g); render(); };
  return h('div', { class: `gr ${g.closed ? 'closed' : ''}`, tabindex: 0, role: 'button', 'aria-expanded': String(!g.closed), title: g.name, onclick: flip, onkeydown: e => { if (e.key === 'Enter' && e.target === e.currentTarget) flip(); },
    ondragover: e => { if (renderNav.drag) { e.preventDefault(); e.currentTarget.classList.add('drop'); } }, ondragleave: e => e.currentTarget.classList.remove('drop'),
    ondrop: e => { e.preventDefault(); const id = renderNav.drag; regroup(id, g.id).then(reload); },
  }, icon('fold'), h('b', {}, g.name), h('small', {}, on ? `${on} из ${list.length}` : list.length),
    tool('all', 'Подключить все', () => openGroup(g.id)), on > 0 && tool('off', 'Отключить все', () => closeGroup(g.id)), tool('edit', 'Изменить группу', () => editGroup(g)));
}
const saveGroup = ({ saved, ...group }, password = null) => call('save_group', { group, password });
const regroup = (id, group, favorite = false) => { const { saved, ...profile } = find(id) ?? {}; return profile.id && (profile.group !== group || profile.favorite !== favorite) ? call('save_profile', { profile: { ...profile, group, favorite }, password: null }) : Promise.resolve(); };
const star = p => { const b = tool('star', p.favorite ? 'Убрать из избранного' : 'В избранное', () => regroup(p.id, p.group, !p.favorite).then(reload), String(p.favorite)); b.classList.add('star'); return b; };
async function move(id, before) {
  if (!id || id === before) return;
  const from = profiles.findIndex(p => p.id === id), to = profiles.findIndex(p => p.id === before);
  const [p] = profiles.splice(from, 1);
  profiles.splice(to, 0, p);
  const ids = profiles.map(p => p.id), target = find(before);
  // Бросили на подключение из другой группы: переезжает туда же.
  // На избранное: становится избранным и остаётся в своей группе.
  await regroup(id, target.favorite ? p.group : target.group, target.favorite);
  await call('reorder', { ids });
  await reload();
}

function renderBar() {
  const p = find(page), s = sessions.get(page), up = [...sessions.values()].filter(s => s.phase === 'connected').length;
  if (full) $('#head').replaceChildren(...opened().map(x => h('button', { class: `chip ${x.id === page ? 'sel' : ''}`, 'data-hue': x.hue, onclick: () => select(x.id) }, x.name)));
  else if (p) $('#head').replaceChildren(...[h('b', {}, p.name), tag(p), h('span', { 'data-label': p.id }, label(p)), p.notes && h('span', { class: 'memo' }, p.notes.replace(/\s+/g, ' '))].filter(Boolean));
  else $('#head').replaceChildren(h('span', {}, up ? `${up} ${plural(up, 'подключение активно', 'подключения активны', 'подключений активно')}` : 'Нет активных подключений'));
  const live = s?.phase === 'connected';
  $('#acts').replaceChildren(...[
    p && !full && star(p),
    full && tool('pin', settings.bar_pin ? 'Открепить панель' : 'Закрепить панель вверху экрана', () => { setting('bar_pin', !settings.bar_pin); document.body.classList.remove('reveal'); render(); }, String(settings.bar_pin)),
    p && profiles.length > 1 && tool('deck', 'Другой сервер (Ctrl+Alt+M)', () => call('open_jump')),
    p && opened().length > 1 && tool('tiles', 'Все рядом', () => setTiles(!settings.tiles), settings.tiles),
    live && tool('type', 'Набрать текст из буфера обмена нажатиями клавиш (Ctrl+Alt+Insert)', () => act(page, 'paste')),
    live && tool('keys', 'Отправить Ctrl+Alt+Del', () => act(page, 'cad')),
    s && !full && (s.detached ? tool('pop', 'Вернуть в это окно', () => act(page, 'attach')) : tool('pop', 'Открыть в отдельном окне', () => act(page, 'detach'))),
    live && screens.length > 1 && tool('screen', 'На другой монитор (Ctrl+Alt+Shift+← →)', () => toScreen(page)),
    p && s && tool('full', full ? 'Выйти из полного экрана (Ctrl+Alt+Enter)' : 'Во весь экран (Ctrl+Alt+Enter)', () => setFull(!full)),
    s && tool('off', 'Отключить', () => close(page)),
  ].filter(Boolean));
}

function renderHome() {
  // Перерисовка оборвала бы перетаскивание.
  if (renderHome.drag) return;
  if (!profiles.length) return $('#page').replaceChildren(h('div', { class: 'nothing' }, icon('desk'), h('h1', {}, 'Добавьте первый компьютер'),
    h('p', {}, 'Нужны адрес, логин и пароль. Если у вас уже есть файлы .rdp, их можно импортировать.'),
    h('div', {}, h('button', { class: 'primary', onclick: () => edit() }, 'Добавить подключение'), h('button', { onclick: importFiles }, 'Импорт .rdp'))));
  const up = [...sessions.values()].filter(s => s.phase === 'connected').length, list = matching();
  const card = p => {
    const shot = sessions.has(p.id) && shots.get(p.id), slim = settings.compact && !sessions.has(p.id), odd = !sessions.has(p.id) && doubt(p);
    const view = h('div', { class: `view ${shot ? 'has' : ''}` }, icon('desk'), tag(p), away(sessions.get(p.id)) && h('div', { class: 'over' }, tool('pop', 'Вернуть в это окно', () => act(p.id, 'attach')), screens.length > 1 && tool('screen', 'На другой монитор', () => toScreen(p.id))));
    if (shot) view.style.backgroundImage = `url(${shot})`;
    return h('article', { class: `card ${slim ? 'slim' : ''} ${look(sessions.get(p.id)) || (reach[p.id] ? 'up' : '')}`, 'data-mark': p.mark || null, title: [!sessions.has(p.id) && reach[p.id] && 'Сервер доступен', p.notes].filter(Boolean).join('\n') || null, 'data-hue': p.hue, tabindex: 0, draggable: 'true', onclick: () => select(p.id), onkeydown: e => { if (e.key === 'Enter' && e.target === e.currentTarget) select(p.id); },
      ondragstart: e => { e.dataTransfer.setData('application/x-multirdp', p.id); e.dataTransfer.effectAllowed = 'move'; renderHome.drag = true; }, ondragend: e => { renderHome.drag = false; renderHome(); if (e.dataTransfer.dropEffect === 'none') dropOut(p.id); } }, ...(slim ? [] : [view]),
      h('footer', {}, h('i', { class: 'dot' }), h('div', { class: 'txt' }, h('b', {}, p.name), h('span', { 'data-label': p.id }, label(p)), p.notes && h('span', { class: 'memo' }, p.notes.replace(/\s+/g, ' ')), odd && h('span', { class: 'odd', title: odd }, odd)), slim && tag(p), star(p),
        tool('edit', 'Изменить', () => edit(p)), sessions.has(p.id) && tool('off', 'Отключить', () => close(p.id))));
  };
  // Поле поиска остаётся на месте, иначе каждое обновление сбивало бы набор.
  if (!$('#page .cards')) {
    query = '';
    $('#page').replaceChildren(
      h('header', {}, h('div', {}, h('h1'), h('p', {}, screens.length > 1 ? 'Нажмите на компьютер, чтобы подключиться. Чтобы открыть его на другом мониторе, перетащите туда карточку.' : 'Нажмите на компьютер, чтобы подключиться или вернуться к нему.')),
        h('input', { type: 'search', placeholder: 'Найти или ввести адрес', title: 'Ctrl+F', 'aria-label': 'Найти или ввести адрес', autocomplete: 'off', spellcheck: 'false', oninput: e => { query = e.target.value.trim(); renderHome(); }, onkeydown: e => { if (e.key === 'Enter') quick(); if (e.key === 'Escape') { e.target.value = query = ''; renderHome(); } } }),
        h('span', { id: 'mode' }), h('button', { class: 'primary', onclick: () => edit() }, 'Добавить')),
      h('div', { class: 'sets' }), h('div', { class: 'cards' }));
  }
  $('#page h1').textContent = up ? `${plural(up, 'Открыт', 'Открыто', 'Открыто')} ${up} ${plural(up, 'рабочий стол', 'рабочих стола', 'рабочих столов')}` : 'Рабочие столы';
  $('#mode').replaceChildren(tool(settings.compact ? 'cards' : 'rows', settings.compact ? 'Показать все карточками' : 'Показать закрытые строками', () => { setting('compact', !settings.compact); renderHome(); }));
  const places = s => { const n = new Set(s.items.map(i => i.screen)).size; return `${s.items.length} ${plural(s.items.length, 'сервер', 'сервера', 'серверов')}` + (n > 1 ? `, ${n} ${plural(n, 'монитор', 'монитора', 'мониторов')}` : ''); };
  const chosen = sets.filter(s => !query || fits(query, [s.name, 'набор']));
  $('#page .sets').replaceChildren(...(profiles.length < 2 ? [] : [
    ...chosen.map(s => h('div', { class: 'set' }, h('button', { title: s.items.map(i => find(i.id)?.name).filter(Boolean).join('\n'), onclick: () => openSet(s) }, icon('set'), h('span', {}, h('b', {}, s.name), h('small', {}, places(s)))), tool('edit', `Изменить набор «${s.name}»`, () => editSet(s)))),
    !query && h('button', { class: 'quiet new', title: 'Набор открывает несколько серверов одной кнопкой', onclick: () => editSet() }, icon('plus'), sets.length ? 'Набор' : 'Создать набор серверов')].filter(Boolean)));
  // Открытые идут первыми: у них картинки, и строки не рвут сетку.
  const lay = own => { const up = own.filter(p => !settings.compact || sessions.has(p.id)), down = own.filter(p => !up.includes(p)); return [...up.map(card), ...(up.length && down.length ? [h('i', { class: 'br' })] : []), ...down.map(card)]; };
  const title = (g, own) => h('div', { class: 'title' }, h('h2', {}, g.name), own.some(p => sessions.has(p.id)) && h('button', { class: 'quiet', onclick: () => closeGroup(g.id) }, 'Отключить все'), own.some(p => !sessions.has(p.id)) && h('button', { class: 'quiet', onclick: () => openGroup(g.id) }, 'Подключить все'), tool('edit', 'Изменить группу', () => editGroup(g)));
  const grouped = groups.flatMap(g => { const own = list.filter(p => p.group === g.id && !p.favorite); return own.length ? [title(g, own), ...lay(own)] : []; });
  const fav = list.filter(p => p.favorite), rest = list.filter(p => loose().includes(p)), head = text => h('div', { class: 'title' }, h('h2', {}, text));
  $('#page .cards').replaceChildren(...(fav.length ? [head('Избранное'), ...lay(fav), ...(rest.length ? [head('Остальные')] : [])] : []), ...lay(rest), ...grouped, ...(list.length ? [] : [h('div', { class: 'none' }, h('p', {}, `«${query}» нет в списке.`), isHost(query) && h('button', { class: 'primary', onclick: quick }, `Подключиться к ${query}`))]));
}
const matching = () => profiles.filter(p => !query || fits(query, [p.name, p.host, p.login, p.notes, groups.find(g => g.id === p.group)?.name]));
const isHost = s => /^[^\s/\\]+$/.test(s) && /[.:]|^[a-z0-9-]{2,}$/i.test(s);
/* Enter в поиске: первый найденный, а незнакомый адрес становится новым подключением. */
async function quick() {
  if (!query) return;
  const [p] = matching();
  if (p) return select(p.id);
  if (!isHost(query)) return;
  const id = await call('save_profile', { profile: { ...blank(), host: query }, password: null });
  await reload(); select(id);
}

/* ---------- Настройки ---------- */
const setting = (name, value) => { settings[name] = value; saveSettings(); if ($('#page .prefs')) states(); };
function toggle(name, title, note, after) {
  const box = h('input', { type: 'checkbox', role: 'switch', 'data-set': name, onchange: e => { setting(name, e.target.checked); after?.(); } }); box.checked = settings[name];
  return h('label', { class: 'opt' }, h('span', {}, h('b', {}, title), note && h('small', {}, note)), box);
}
/* Выбор из списка: в настройке хранится номер строки. */
function pick(name, title, note, names, save = n => setting(name, n)) {
  const list = h('select', { 'data-pick': name, onchange: e => save(Number(e.target.value)) }, ...names.map((text, i) => h('option', { value: i }, text)));
  list.value = settings[name];
  return h('label', { class: 'opt' }, h('span', {}, h('b', {}, title), note && h('small', {}, note)), list);
}
function startup() {
  const box = h('input', { type: 'checkbox', role: 'switch', onchange: e => call('set_autostart', { on: e.target.checked }).catch(() => { box.checked = !box.checked; }) });
  invoke('autostart').then(on => { box.checked = on; });
  return h('label', { class: 'opt' }, h('span', {}, h('b', {}, 'Запускать вместе с Windows'), h('small', {}, 'Окно не открывается, программа ждёт в трее')), box);
}
/* Разделы настроек. Каждая запись в body — отдельная строка, по ним работает поиск. */
function parts() {
  const themes = h('div', { class: 'themes', role: 'radiogroup', 'aria-label': 'Тема' }, ...[['auto', 'Как в Windows'], ['light', 'Светлая'], ['dark', 'Тёмная']].map(([id, name]) =>
    h('button', { role: 'radio', 'data-id': id, 'aria-checked': String(settings.theme === id), onclick: e => {
      setting('theme', id); theme();
      for (const b of e.currentTarget.parentNode.children) b.setAttribute('aria-checked', String(b.dataset.id === id));
    } }, h('i', { class: `mini ${id}` }), name)));
  const keys = [[['Ctrl', 'Alt', 'M'], 'Быстрый переход, из любой программы'], [['Ctrl', 'Alt', '1…9'], 'Подключение по номеру в списке'], [['Ctrl', 'Alt', '← →'], 'Соседнее открытое подключение'], [['Ctrl', 'Alt', 'Enter'], 'Во весь экран и обратно'], [['Ctrl', 'Alt', 'Shift', '← →'], 'Перенести стол на соседний монитор'], [['Ctrl', 'Alt', 'Home'], 'Обзор'], [['Ctrl', 'Alt', 'Insert'], 'Набрать текст из буфера обмена нажатиями клавиш'], [['Ctrl', 'Alt', 'End'], 'Ctrl+Alt+Del на удалённом компьютере']];
  const views = h('div', { class: 'seg', role: 'radiogroup', 'aria-label': 'Вид быстрого перехода' }, ...[['drum', 'Барабан'], ['fan', 'Веер'], ['list', 'Список']].map(([id, name]) =>
    h('button', { role: 'radio', 'data-id': id, 'aria-checked': String(settings.jump_view === id), onclick: e => { setting('jump_view', id); for (const b of e.currentTarget.parentNode.children) b.setAttribute('aria-checked', String(b.dataset.id === id)); } }, name)));
  const box = (...items) => h('div', { class: 'box' }, ...items);
  const others = profiles.filter(p => !groups.some(g => g.id === p.group));
  const only = h('button', { class: 'chip', 'aria-pressed': 'false', onclick: () => { only.setAttribute('aria-pressed', String(only.getAttribute('aria-pressed') !== 'true')); sift(); } });
  return [
    { id: 'main', icon: 'gear', name: 'Общие', lead: 'Запуск, трей и обновления.', body: [box(startup(),
      toggle('restore', 'Открывать прошлые подключения при запуске'),
      toggle('close_to_tray', 'Закрывать в трей', 'Крестик прячет окно, подключения остаются. Выход есть в меню значка'),
      toggle('auto_update', 'Обновлять программу автоматически', 'Ставит новую версию, когда окно свёрнуто и ничего не открыто'))] },
    { id: 'look', icon: 'look', name: 'Вид', lead: 'Тема, обзор и переключение серверов.', body: [box(h('div', { class: 'opt wide' }, h('b', {}, 'Тема'), themes),
      toggle('glass', 'Стекло', 'Полупрозрачные панели поверх размытых обоев рабочего стола. Подходит к любой теме', theme),
      toggle('compact', 'Компактный обзор', 'Картинки только у открытых столов, остальные строками'),
      h('div', { class: 'opt', role: 'group' }, h('span', {}, h('b', {}, 'Быстрый переход'), h('small', {}, 'Окно по Ctrl+Alt+M и кнопке в заголовке стола')), views))] },
    { cap: 'Подключения' },
    { id: 'logins', icon: 'key', name: 'Логины и пароли', only, lead: 'С ними программа входит сама. Если пароль нужно ввести вручную, они появятся в подсказке рядом с окном Windows. Пароли хранит диспетчер учётных данных Windows.',
      state: () => { const n = profiles.filter(p => !p.saved).length; only.textContent = `Без пароля: ${n}`; only.hidden = !n && only.getAttribute('aria-pressed') !== 'true'; return !profiles.length ? '' : n ? [`Без пароля: ${n}`, 'warn'] : ['Все пароли сохранены']; },
      body: [h('div', { class: 'row' }, h('button', { onclick: () => edit() }, 'Добавить подключение'), h('button', { onclick: () => editGroup() }, 'Добавить группу'), h('button', { class: 'quiet', onclick: importFiles }, 'Импорт файлов .rdp'), only),
        !profiles.length && !groups.length && h('p', { class: 'lead' }, 'Подключений пока нет.'),
        others.length > 0 && box(groups.length > 0 && h('div', { class: 'grow' }, h('b', {}, 'Без группы')), ...others.map(login)),
        ...groups.map(g => box(groupRow(g), ...members(g.id).map(login)))].filter(Boolean) },
    { id: 'desk', icon: 'desk', name: 'Рабочий стол', lead: 'Как ведёт себя открытый стол.', body: [box(
      toggle('grab_keys', 'Передавать Alt+Tab и клавишу Win на удалённый компьютер', 'Действует со следующего подключения'),
      toggle('bar_pin', 'Закрепить панель вверху экрана', 'Для стола во весь экран. Стол под панелью становится немного ниже, ничего не закрывая'))] },
    { id: 'link', icon: 'bell', name: 'Связь', lead: 'Доступность серверов и уведомления.', body: [box(
      toggle('notify', 'Сообщать об обрыве связи', 'Уведомлением Windows, когда программа не на виду'),
      toggle('probe', 'Проверять, доступны ли серверы', 'Раз в 2 минуты, пока видно окно или виджет'))] },
    { cap: 'Под рукой' },
    { id: 'widget', icon: 'wid', name: 'Виджет', lead: 'Небольшое окно со списком серверов.', state: () => settings.widget ? ['Включён'] : '', body: [box(
      toggle('widget', 'Показывать на экране', 'Нажатие на сервер открывает его рабочий стол. Виджет можно перетащить за верхнюю строку, а правая кнопка мыши открывает его меню'),
      toggle('widget_tiles', 'Картинки рабочих столов', 'Вместо простого списка, для открытых подключений'),
      toggle('widget_open_only', 'Только открытые подключения'),
      toggle('widget_top', 'Поверх других окон', 'Над окном во весь экран виджет прячется'),
      pick('widget_pin', 'Место на экране', 'На том мониторе, где виджет сейчас. Рядом с краем он притягивается и сам',
        ['Свободно', 'Слева вверху', 'Вверху по центру', 'Справа вверху', 'Слева по центру', 'Справа по центру', 'Слева внизу', 'Внизу по центру', 'Справа внизу'], pin => call('widget_pin', { pin })),
      toggle('widget_lock', 'Запретить перетаскивание', 'Чтобы не сдвинуть виджет случайно'),
      pick('widget_glass', 'Прозрачность стекла', '', ['Высокая', 'Средняя', 'Низкая']))] },
    { id: 'keys', icon: 'keys', name: 'Горячие клавиши', lead: 'Управление без мыши.', state: () => settings.jump && !jumpReady ? ['Ctrl+Alt+M заняты', 'warn'] : '', body: [box(
      toggle('jump', 'Быстрый переход по Ctrl+Alt+M', jumpReady ? 'Окошко поиска поверх любой программы: пара букв и Enter' : 'Сейчас эти клавиши занимает другая программа'),
      toggle('hotkeys', 'Остальные клавиши', 'Работают, пока открыто окно программы или рабочий стол')),
      box(...keys.map(([k, what]) => h('div', { class: 'opt keyrow' }, h('span', {}, what), h('span', { class: 'kb' }, ...k.map(x => h('kbd', {}, x))))))] },
    { cap: 'Данные' },
    { id: 'copy', icon: 'copy', name: 'Копия настроек', lead: 'Подключения, группы, наборы и настройки в одном файле, чтобы перенести их на другой компьютер. Паролей в файле нет, их нужно будет ввести заново.',
      body: [h('div', { class: 'row' }, h('button', { onclick: exportSettings }, 'Сохранить в файл'), h('button', { onclick: importSettings }, 'Загрузить из файла'))] },
  ];
}
function renderSettings() {
  // Соседние сеансы обновляются постоянно, а набранное здесь пропасть не должно.
  const key = JSON.stringify([profiles.map(p => [p.id, p.name, p.host, p.port, p.hue, p.group]), groups.map(g => [g.id, g.name, g.user, g.saved]), jumpReady]);
  if ($('#page .prefs') && renderSettings.key === key) return states();
  renderSettings.key = key;
  const query = $('#page .prefs .find')?.value ?? '', list = renderSettings.parts = parts();
  for (const p of list) if (p.id) {
    p.node = h('section', { 'data-part': p.id }, h('h2', {}, p.name), h('p', { class: 'lead' }, p.lead), ...p.body);
    p.button = h('button', { onclick: () => { find.value = ''; renderSettings.at = p.id; sift(); $('#page').scrollTop = 0; } }, icon(p.icon), h('span', {}, p.name, h('small', {})));
  }
  const find = h('input', { class: 'find', type: 'search', placeholder: 'Найти настройку', 'aria-label': 'Найти настройку или сервер', spellcheck: 'false', oninput: () => { sift(); $('#page').scrollTop = 0; }, onkeydown: e => { if (e.key === 'Escape' && find.value) { e.stopPropagation(); find.value = ''; sift(); } } });
  find.value = query;
  $('#page').replaceChildren(h('div', { class: 'prefs' }, h('div', { class: 'setup' }, h('h1', {}, 'Настройки'), h('div', { class: 'top' }),
    h('nav', { 'aria-label': 'Разделы настроек' }, find, ...list.map(p => p.button ?? h('div', { class: 'cap' }, p.cap))), h('div', { class: 'pane' }))));
  states(); sift();
}
/* Подписи под разделами и строки логинов. */
function states() {
  for (const r of document.querySelectorAll('#page .pane .login')) r.sync();
  for (const p of renderSettings.parts) if (p.id) {
    const [text, kind] = p.state?.() || [''], e = p.button.querySelector('small');
    e.textContent = text; e.className = kind ?? '';
  }
}
/* Показывает выбранный раздел, а при поиске всё подходящее из всех сразу. */
function sift() {
  const query = $('#page .find').value.trim(), all = renderSettings.parts.filter(p => p.id), at = all.find(p => p.id === renderSettings.at) ?? all[0], shown = [];
  for (const p of all) {
    const whole = !query || fits(query, [p.name]), empty = p.only?.getAttribute('aria-pressed') === 'true';
    let any = whole;
    for (const e of p.node.querySelectorAll('.opt, .login')) {
      const hit = whole || fits(query, e.terms?.() ?? [e.textContent]);
      e.hidden = !hit || (empty && !!e.terms && find(e.dataset.id)?.saved); any ||= hit;
    }
    for (const e of p.node.querySelectorAll('.box')) { const rows = [...e.querySelectorAll('.opt, .login')]; e.hidden = (!whole || empty) && rows.every(r => r.hidden); }
    for (const e of p.node.querySelectorAll(':scope > .row, :scope > .lead')) e.hidden = !whole;
    p.button.setAttribute('aria-current', String(!query && p === at));
    if (query ? any : p === at) shown.push(p.node);
  }
  // Название раздела стоит в одной строке с заголовком страницы, чтобы список разделов и настройки начинались вровень.
  $('#page .setup .top').replaceChildren(h('h2', {}, query ? 'Результаты поиска' : at.name), h('p', {}, !query ? at.lead : shown.length ? 'Подходящее из всех разделов.' : 'Ничего не нашлось.'));
  $('#page .pane').classList.toggle('solo', !query);
  $('#page .pane').replaceChildren(...shown);
  // Пока раздел не был виден, настройку могли поменять в другом месте.
  for (const e of document.querySelectorAll('[data-set]')) e.checked = settings[e.dataset.set];
  for (const r of document.querySelectorAll('#page .pane .login')) r.sync();
}
async function exportSettings() { if (await call('export_settings')) toast('Копия настроек сохранена'); }
async function importSettings() {
  const n = await call('import_settings');
  if (n == null) return;
  renderSettings.key = '';
  await reload();
  toast(n ? `Настройки загружены. Добавлено подключений: ${n}` : 'Настройки загружены. Новых подключений в файле нет');
}
/* Общий логин группы правится в её окне: он действует сразу на несколько строк ниже. */
const groupRow = g => h('div', { class: 'grow' }, h('div', { class: 'txt' }, h('b', {}, g.name), h('span', {}, g.user ? `Общий логин ${g.user}, пароль ${g.saved ? 'сохранён' : 'не задан'}` : 'Общего логина нет')), h('button', { class: 'quiet', onclick: () => editGroup(g) }, g.user ? 'Изменить' : 'Задать общий логин'));
/* Строка с логином и паролем одного подключения. Поля открываются по нажатию. */
function login(p) {
  const user = h('input', { value: p.user, autocomplete: 'off', spellcheck: 'false', placeholder: 'user или DOMAIN\\user', 'aria-label': 'Логин' });
  const pass = h('input', { type: 'password', autocomplete: 'new-password', 'aria-label': 'Пароль' });
  const eye = h('button', { type: 'button', class: 'quiet', onclick: () => { const on = pass.type === 'password'; pass.type = on ? 'text' : 'password'; eye.textContent = on ? 'Скрыть' : 'Показать'; } }, 'Показать');
  const save = h('button', { class: 'primary' }, 'Сохранить'), forget = h('button', { type: 'button', class: 'danger ghost', onclick: () => store('') }, 'Удалить пароль');
  const state = h('span', { class: 'state' }), who = h('span', {}), now = () => find(p.id) ?? p;
  const mark = () => {
    const { saved, user: was, group } = now(), shared = groups.find(g => g.id === group && g.user);
    // Пока своего логина нет, работают логин и пароль группы.
    const inherits = !!shared && !user.value.trim();
    user.placeholder = shared ? `Из группы: ${shared.user}` : 'user или DOMAIN\\user';
    pass.disabled = inherits; if (inherits) pass.value = '';
    pass.placeholder = inherits ? 'Из группы' : saved && was ? 'Сохранён' : 'Не задан';
    state.textContent = inherits ? (saved ? 'Пароль группы' : 'У группы нет пароля') : saved ? 'Пароль сохранён' : 'Пароль не задан'; state.classList.toggle('ok', saved);
    who.textContent = [p.port === 3389 ? p.host : `${p.host}:${p.port}`, was || shared?.user].filter(Boolean).join(' · ');
    save.hidden = !pass.value && user.value.trim() === was; eye.hidden = !pass.value; forget.hidden = !saved || inherits || !!pass.value;
  };
  const store = async password => {
    const { saved, ...profile } = now();
    await call('save_profile', { profile: { ...profile, user: user.value.trim() }, password });
    pass.value = ''; pass.type = 'password'; eye.textContent = 'Показать';
    profiles = (await invoke('snapshot')).profiles;
    known = user.value = now().user; mark(); show(false); states();
    const s = sessions.get(p.id);
    if (password !== '' && s && ['password', 'stopped'].includes(s.phase)) open(p.id);
    toast(password === '' ? `Пароль для «${p.name}» удалён` : `Сохранено для «${p.name}»` + (s?.phase === 'connected' ? '. Подействует при следующем подключении.' : ''));
  };
  let known = p.user;
  const fields = h('div', { class: 'fields' }, h('div', { class: 'cols two' }, h('label', {}, 'Логин', user), h('label', {}, 'Пароль', pass)),
    h('div', { class: 'row' }, save, eye, forget, h('button', { type: 'button', class: 'quiet', onclick: () => edit(now()) }, 'Все параметры')));
  const head = h('button', { type: 'button', class: 'who', onclick: () => show(fields.hidden) }, h('div', { class: 'ico' }, initials(p.name)), h('div', { class: 'txt' }, h('b', {}, p.name), who), state, icon('fold'));
  const row = h('form', { class: 'login', 'data-id': p.id, 'data-hue': p.hue, oninput: mark, onsubmit: e => { e.preventDefault(); if (!save.hidden) store(pass.value || null).catch(() => {}); } }, head, fields);
  const show = on => {
    // Открыта одна строка. Ту, где есть несохранённое, не сворачиваем.
    if (on) for (const r of document.querySelectorAll('#page .login')) if (r !== row) r.shut();
    fields.hidden = !on; head.setAttribute('aria-expanded', String(on));
    if (on) (user.value && !pass.disabled ? pass : user).focus();
  };
  row.shut = () => { if (save.hidden) show(false); };
  row.terms = () => [now().name, now().host, now().user, groups.find(g => g.id === now().group)?.name];
  // Логин могли поменять в карточке подключения. Набранное здесь не трогаем.
  row.sync = () => { if (user.value.trim() === known) known = user.value = now().user; mark(); };
  mark(); show(false);
  return row;
}

/* ---------- Журнал ---------- */
const span = s => s < 60 ? `${s} с` : s < 3600 ? `${Math.floor(s / 60)} мин` : `${Math.floor(s / 3600)} ч ${Math.floor(s % 3600 / 60)} мин`;
async function renderJournal() {
  const list = (await invoke('journal')).reverse();
  if (page || view !== 'journal') return;
  const time = t => new Date(t * 1000).toLocaleTimeString('ru', { hour: '2-digit', minute: '2-digit' });
  const day = t => new Date(t * 1000).toLocaleDateString('ru', { day: 'numeric', month: 'long', year: 'numeric' });
  const days = Map.groupBy(list, e => day(e.at)), top = $('#page').scrollTop;
  const row = e => {
    const open = e.up && !e.end && !e.why;
    const what = open ? 'Сейчас открыт' : e.why + (e.times > 1 ? `. Попыток: ${e.times}` : '');
    return h('div', { class: `jr ${open ? 'on' : e.up ? '' : 'bad'}` }, h('time', {}, time(e.at) + (e.end && time(e.end) !== time(e.at) ? `–${time(e.end)}` : '')), h('i', { class: 'dot' }), h('div', { class: 'txt' }, h('b', {}, find(e.id)?.name ?? e.name), h('span', {}, what)),
      h('small', {}, !e.up ? 'Не подключился' : e.end ? span(e.end - e.at) : ''));
  };
  $('#page').replaceChildren(h('div', { class: 'about journal' },
    h('div', { class: 'title' }, h('h1', {}, 'Журнал'), list.length > 0 && h('button', { class: 'quiet', onclick: () => ask('Очистить журнал?', 'Записи об открытых сейчас столах останутся.', async () => { await call('clear_journal'); renderJournal(); }, 'Очистить') }, 'Очистить')),
    ...(list.length ? [...days].map(([d, all]) => h('section', {}, h('h2', {}, d), ...all.map(row))) : [h('section', {}, h('p', {}, 'Пока пусто. Здесь будет видно, когда вы подключались, сколько работали и почему связь оборвалась.'))])));
  $('#page').scrollTop = top;
}

/* ---------- О программе ---------- */
const update = { found: null, busy: '', percent: null, note: '' };
function renderAbout() {
  const f = update.found, go = h('button', { class: f ? 'primary' : '', disabled: !!update.busy, onclick: runUpdate }, f ? 'Установить' : 'Проверить');
  const state = update.busy === 'check' ? 'Проверяю…' : update.busy === 'install' ? (update.percent == null ? 'Скачиваю…' : `Скачиваю, ${update.percent}%`) : f ? `Доступна версия ${f.version}` : update.note || `Установлена версия ${version}`;
  const logo = document.querySelector('.brand svg').cloneNode(true), link = (what, text) => h('button', { onclick: () => invoke('open_link', { what }) }, text);
  const day = d => new Date(`${d}T12:00`).toLocaleDateString('ru', { day: 'numeric', month: 'long', year: 'numeric' });
  const top = $('#page').scrollTop;
  $('#page').replaceChildren(h('div', { class: 'about' }, h('h1', {}, 'О программе'),
    h('section', { class: 'top' }, logo, h('div', {}, h('h2', {}, 'MultiRDP'), h('p', {}, `Версия ${version}. Несколько удалённых рабочих столов в одном окне.`)),
      h('div', { class: 'row' }, link('home', 'Страница на GitHub'), link('issues', 'Сообщить о проблеме'))),
    h('div', { class: 'box' }, h('div', { class: 'opt' }, h('span', {}, h('b', {}, 'Обновления'), h('small', {}, state), f && opened().length ? h('small', {}, 'Программа перезапустится, открытые столы отключатся. Работа на серверах сохранится.') : null), go),
      toggle('auto_update', 'Обновлять автоматически', 'Проверяет каждые 6 часов и ставит, когда окно свёрнуто и ничего не открыто')),
    h('section', {}, h('h2', {}, 'Что нового'), ...CHANGELOG.map(r => h('div', { class: 'rel' }, h('h3', {}, r.version, h('span', {}, day(r.date) + (r.version === version ? ', установлена у вас' : ''))), h('ul', {}, ...r.items.map(t => h('li', {}, t))))))));
  $('#page').scrollTop = top;
}
async function runUpdate() {
  if (update.busy) return;
  const install = !!update.found;
  Object.assign(update, { busy: install ? 'install' : 'check', percent: null, note: '' }); redraw();
  try {
    if (install) await call('install_update');
    else { update.found = await call('check_update'); if (!update.found) update.note = 'У вас последняя версия'; }
  } catch { /* показано уведомлением */ }
  update.busy = ''; redraw();
}
function redraw() { $('#info').classList.toggle('new', !!update.found); if (view === 'about' && !page) renderAbout(); }

function renderStage() {
  const stage = $('#stage');
  // Набранный пароль не должен пропасть, когда обновится соседний сеанс.
  if (stage.contains(document.activeElement) && document.activeElement.matches('input') && sessions.get(document.activeElement.form?.dataset.id)?.phase === 'password' && renderStage.key === stageKey()) return;
  renderStage.key = stageKey();
  const list = shown();
  stage.classList.toggle('tiles', list.length > 1);
  stage.style.setProperty('--cols', Math.ceil(Math.sqrt(list.length)));
  stage.replaceChildren(...list.map(p => {
    const s = sessions.get(p.id), live = s?.phase === 'connected' && !s.detached;
    const back = h('div', { class: 'back' });
    if (shots.get(p.id)) back.style.backgroundImage = `url(${shots.get(p.id)})`;
    return h('section', { class: `cell ${look(s)} ${live ? '' : 'off'} ${p.id === page ? 'sel' : ''}`, 'data-hue': p.hue },
      h('header', { onclick: () => select(p.id), ondblclick: () => setTiles(false) }, h('i', { class: 'dot' }), h('b', {}, p.name), tag(p), tool('x', 'Отключить', () => close(p.id))),
      h('div', { class: 'desk', 'data-desk': p.id }, back, live ? null : message(p, s)));
  }));
  stage.querySelector('[data-focus]')?.focus();
}
const shown = () => { const open = opened().filter(p => p.id === page || !sessions.get(p.id).detached); return settings.tiles && open.length > 1 ? open.slice(0, 9) : [find(page)].filter(Boolean); };
const stageKey = () => shown().map(p => p.id + sessions.get(p.id)?.phase + sessions.get(p.id)?.vpn + sessions.get(p.id)?.detached + (p.id === page)).join();

function message(p, s) {
  const say = (...kids) => h('div', { class: 'say' }, ...kids.filter(Boolean)), row = (...kids) => h('div', { class: 'row' }, ...kids.filter(Boolean));
  const again = (text, main = true) => h('button', { class: main ? 'primary' : '', onclick: () => act(p.id, 'retry') }, text), stop = h('button', { class: 'quiet', onclick: () => close(p.id) }, 'Отключить');
  const thin = !p.slow && !s?.vpn && h('button', { class: 'quiet', title: 'Меньше трафика и терпеливее к задержкам', onclick: () => thrifty(p) }, 'Сеть медленная');
  const vpn = s?.vpn && h('p', { class: 'tip' }, s.vpn === 'off' ? 'Похоже, VPN не включён: раньше этот сервер открывался через него. Как только он включится, программа подключится сама.' : 'Возможно, нужен VPN: адрес похож на внутренний, а путь к нему идёт через обычный интернет.');
  if (!s) return say(h('h2', {}, p.name), h('p', {}, label(p)), row(h('button', { class: 'primary', onclick: () => open(p.id) }, 'Подключиться')));
  if (s.phase === 'connecting') return say(h('div', { class: 'ring' }), h('h2', {}, s.attempt ? 'Переподключение…' : 'Подключение…'), vpn, h('p', {}, s.note || (p.slow ? `${p.host}. На медленной сети это может занять минуту.` : p.host)), row(...[vpn && hasVpn && h('button', { class: 'primary', onclick: () => call('open_vpn') }, 'Открыть MultiVPN'), thin, stop].filter(Boolean)));
  if (s.phase === 'waiting') return say(h('div', { class: 'ring' }), h('h2', {}, s.note), vpn, h('p', { 'data-wait': p.id }, wait(s)), row(...[s.vpn && hasVpn && h('button', { class: 'primary', onclick: () => call('open_vpn') }, 'Открыть MultiVPN'), again('Подключиться сейчас', !(s.vpn && hasVpn)), thin, stop].filter(Boolean)));
  if (s.phase === 'password') {
    const form = h('form', { 'data-id': p.id, onsubmit: e => { e.preventDefault(); const f = e.target; call('password', { id: p.id, user: f.user.value.trim(), password: f.pass.value, remember: f.keep.checked }).then(reload); } },
      h('label', {}, 'Логин', h('input', { name: 'user', value: p.login, autocomplete: 'off', spellcheck: 'false' })), h('div', { class: 'names', 'data-names': p.id }, ...names(p, s)),
      h('label', {}, 'Пароль', h('input', { name: 'pass', type: 'password', autocomplete: 'off', 'data-focus': p.id === page })),
      h('label', { class: 'check' }, h('input', { name: 'keep', type: 'checkbox', checked: true }), 'Запомнить пароль'), row(h('button', { class: 'primary' }, 'Подключиться'), h('button', { type: 'button', class: 'quiet', onclick: () => close(p.id) }, 'Отмена')));
    return say(h('h2', {}, 'Вход на компьютер'), h('p', { class: s.note ? 'wrong' : '' }, s.note || p.host), form);
  }
  return say(h('h2', {}, 'Отключено'), h('p', {}, s.note), row(again('Подключиться снова'), h('button', { class: 'quiet', onclick: () => edit(p) }, 'Изменить'), h('button', { class: 'quiet', onclick: () => close(p.id) }, 'Закрыть')));
}
/* Логин без домена сервер мог понять не так. Предлагаем полные, но сами не перебираем: лишняя неудача приближает блокировку. */
function names(p, s) {
  if (!s?.names || !p.login || /[\\@]/.test(p.login)) return [];
  const pick = (place, note) => h('button', { type: 'button', onclick: e => {
    const f = e.target.closest('form'); f.user.value = `${place}\\${p.login}`;
    if (p.saved) f.pass.placeholder = 'Сохранён, можно не вводить';
    f.pass.focus();
  } }, h('b', {}, `${place}\\${p.login}`), h('small', {}, note));
  return [h('p', {}, 'Вход без домена не удался. Чья это учётная запись?'), s.names.domain && pick(s.names.domain, 'Домена'), s.names.server && pick(s.names.server, 'Самого сервера')].filter(Boolean);
}
/* Включает режим медленной сети и начинает подключение заново. */
async function thrifty(p) {
  const { saved, ...profile } = p;
  await call('save_profile', { profile: { ...profile, slow: true }, password: null });
  await reload();
  await call('open', { id: p.id });
  act(p.id, 'retry');
}
const wait = s => `Следующая попытка через ${left(s)} с. Попытка ${s.attempt}.`;

/* Сообщает движку, где на странице место под рабочие столы. */
function sync() {
  const stage = $('#stage').getBoundingClientRect(), k = devicePixelRatio, px = v => Math.round(v * k);
  const blocked = !page || document.querySelector('dialog[open]');
  const cells = blocked ? [] : [...document.querySelectorAll('[data-desk]')].filter(d => !sessions.get(d.dataset.desk)?.detached).map(d => {
    const r = d.getBoundingClientRect();
    return { id: d.dataset.desk, x: px(r.left), y: px(r.top), w: px(r.right) - px(r.left), h: px(r.bottom) - px(r.top) };
  });
  const area = stage.width ? stage : $('#page').getBoundingClientRect();
  const layout = { cells, area: [px(area.width), px(area.height)], cover: document.body.classList.contains('reveal') ? px(44) : 0 };
  const key = JSON.stringify(layout);
  if (key !== sync.last) { sync.last = key; invoke('layout', { layout }); }
}

/* ---------- Диалоги ---------- */
function dialog(d) { d.showModal(); sync(); }
document.querySelectorAll('dialog').forEach(d => {
  d.addEventListener('close', () => { sync(); if (page) act(page, 'focus'); });
  d.querySelector('[data-cancel]')?.addEventListener('click', () => d.close());
});

/* Окно группы. Без аргумента создаёт новую. */
function editGroup(g) {
  const d = $('#group'), f = d.querySelector('form'), wrong = d.querySelector('.wrong');
  d.querySelector('h2').textContent = g ? 'Изменить группу' : 'Новая группа';
  wrong.hidden = true; $('#ungroup').hidden = !g;
  f.name.value = g?.name ?? ''; f.user.value = g?.user ?? ''; f.password.value = ''; f.password.placeholder = g?.saved ? 'Сохранён, можно не вводить' : '';
  f.onsubmit = async e => {
    e.preventDefault();
    try {
      const id = await invoke('save_group', { group: { id: g?.id ?? '', closed: g?.closed ?? false, name: f.name.value, user: f.user.value }, password: f.password.value || null });
      await reload(); d.close();
      // Кто ждал пароля, пробует войти с новым.
      for (const p of members(id)) if (p.inherits && sessions.get(p.id)?.phase === 'password') open(p.id);
    } catch (err) { wrong.textContent = String(err); wrong.hidden = false; }
  };
  $('#ungroup').onclick = () => ask(`Удалить группу «${g.name}»?`, 'Подключения останутся в списке.' + (g.user ? ' Общий логин и пароль будут удалены, у подключений без своего логина его придётся ввести.' : ''), async () => { d.close(); await call('remove_group', { id: g.id }); reload(); });
  dialog(d); f.name.focus();
}
/* Окно набора. Новый сразу предлагает то, что открыто сейчас, и на тех же мониторах. */
async function editSet(s) {
  screens = await invoke('screens');
  const d = $('#set'), f = d.querySelector('form'), wrong = d.querySelector('.wrong');
  d.querySelector('h2').textContent = s ? 'Изменить набор' : 'Новый набор';
  wrong.hidden = true; $('#unset').hidden = !s; f.title.value = s?.name ?? '';
  const was = new Map(s ? s.items.map(i => [i.id, i.screen]) : opened().map(p => [p.id, sessions.get(p.id).detached ? spots[p.id]?.screen ?? '' : '']));
  const rows = profiles.map(p => {
    const on = h('input', { type: 'checkbox' }), at = was.get(p.id) ?? ''; on.checked = was.has(p.id);
    const where = h('select', { 'aria-label': `Где открыть «${p.name}»`, disabled: p.multimon }, ...(p.multimon ? [h('option', { value: '' }, 'На всех мониторах')] : [
      h('option', { value: '' }, 'В окне программы'), ...screens.map((x, i) => h('option', { value: x.name }, `Монитор ${i + 1}, ${x.w}×${x.h}${x.here ? ' (этот)' : ''}`)), at && !screens.some(x => x.name === at) && h('option', { value: at }, 'Отключённый монитор')].filter(Boolean)));
    where.value = p.multimon ? '' : at;
    const sync = () => { where.hidden = !on.checked; }; on.onchange = sync; sync();
    return { id: p.id, on, where, row: h('div', { class: 'pick' }, h('label', { class: 'check' }, on, h('span', {}, p.name), tag(p)), where) };
  });
  $('#picks').replaceChildren(...rows.map(r => r.row));
  f.onsubmit = async e => {
    e.preventDefault();
    const items = rows.filter(r => r.on.checked).map(r => ({ id: r.id, screen: r.where.value }));
    try { await invoke('save_set', { set: { id: s?.id ?? '', name: f.title.value, items } }); await reload(); d.close(); }
    catch (err) { wrong.textContent = String(err); wrong.hidden = false; }
  };
  $('#unset').onclick = () => ask(`Удалить набор «${s.name}»?`, 'Сами подключения останутся.', async () => { d.close(); await call('remove_set', { id: s.id }); reload(); });
  dialog(d); f.title.focus();
}
function ask(title, text, yes, button = 'Удалить') {
  const c = $('#confirm'); c.querySelector('[value=yes]').textContent = button;
  c.querySelector('h2').textContent = title; c.querySelector('.sub').textContent = text;
  c.onclose = () => { if (c.returnValue === 'yes') yes(); };
  c.returnValue = ''; dialog(c);
}

let editing;
const blank = () => ({ id: '', host: '', port: 3389, name: '', user: '', gateway: '', hue: profiles.length % 6, clipboard: true, drives: false, printers: false, audio: 'local', verify: 'ask', admin: false, autostart: false, slow: false, group: '', multimon: false, prompt: false, mark: '', notes: '', favorite: false });
function edit(p) {
  editing = p ?? blank();
  const d = $('#edit'), f = d.querySelector('form');
  d.querySelector('h2').textContent = editing.id ? 'Изменить подключение' : 'Новое подключение';
  d.querySelector('.wrong').hidden = true; d.querySelector('details').open = false; $('#drop').hidden = $('#copy').hidden = !editing.id;
  for (const e of f.elements) if (e.name && e.name !== 'password') e.type === 'checkbox' ? e.checked = editing[e.name] : e.value = editing[e.name];
  f.group.value = groups.find(g => g.id === editing.group)?.name ?? '';
  $('#groups').replaceChildren(...groups.map(g => h('option', { value: g.name })));
  f.password.value = ''; f.password.placeholder = p?.inherits ? 'Из группы' : p?.saved ? 'Сохранён, можно не вводить' : 'Можно ввести позже';
  hues(editing.hue); twin();
  dialog(d); f.host.focus();
}
/* Предупреждает о таком же адресе прямо во время набора. */
function twin() {
  const f = $('#edit form'), [, host, port] = f.host.value.trim().match(/^([^:]+):(\d+)$/) ?? [null, f.host.value.trim(), f.port.value];
  const text = host && doubt({ id: editing.id, name: f.name.value.trim(), host, port: Number(port || 3389), user: f.user.value.trim() || groups.find(g => g.name.toLowerCase() === f.group.value.trim().toLowerCase())?.user || '' });
  $('#same').textContent = text; $('#same').hidden = !text;
}
$('#edit form').oninput = twin;
function hues(on) {
  edit.hue = on;
  $('#hues').replaceChildren(...[0, 1, 2, 3, 4, 5].map(i => h('button', { type: 'button', role: 'radio', 'data-hue': i, 'aria-checked': String(i === on), 'aria-label': `Цвет ${i + 1}`, onclick: () => hues(i) })));
}
$('#edit form').onsubmit = async e => {
  e.preventDefault();
  const f = e.target, port = Number(f.port.value || 3389), wrong = $('#edit .wrong');
  const fail = t => { wrong.textContent = t; wrong.hidden = false; };
  if (!Number.isInteger(port) || port < 1 || port > 65535) return fail('Порт: число от 1 до 65535');
  const profile = { ...editing, hue: edit.hue, port };
  delete profile.saved;
  for (const x of f.elements) if (x.name && !['password', 'port'].includes(x.name)) profile[x.name] = x.type === 'checkbox' ? x.checked : x.value;
  try {
    // Группу вводят названием. Незнакомое название создаёт новую.
    const name = f.group.value.trim(), known = groups.find(g => g.name.toLowerCase() === name.toLowerCase());
    if (!profile.host.trim()) return fail('Укажите адрес компьютера');
    if (f.password.value && !profile.user.trim() && known?.user) return fail('Свой пароль работает только со своим логином. Укажите логин или оставьте оба поля пустыми, тогда они возьмутся из группы.');
    profile.group = !name ? '' : known?.id ?? await invoke('save_group', { group: { name }, password: null });
    const id = await invoke('save_profile', { profile, password: f.password.value || null });
    await reload(); $('#edit').close();
    if (!editing.id) { if (view !== 'settings') select(id); }
    else if (sessions.has(id) && sessions.get(id).phase !== 'connected') open(id);
    else if (sessions.has(id)) toast('Изменения подействуют при следующем подключении');
  } catch (err) { fail(String(err)); }
};
$('#copy').onclick = () => { const { saved, ...p } = editing; $('#edit').close(); edit({ ...p, id: '', name: `${p.name} (копия)`, hue: profiles.length % 6 }); };
$('#drop').onclick = () => {
  const p = editing;
  ask(`Удалить «${p.name}»?`, 'Сохранённый пароль тоже будет удалён. На удалённом компьютере ничего не изменится.', async () => { $('#edit').close(); sessions.delete(p.id); shots.delete(p.id); await call('remove_profile', { id: p.id }); reload(); });
};
/* Есть ли что-то за краями прокрутки: там содержимое тает, а не обрывается. */
for (const e of [$('#nav'), $('#page')]) {
  const edges = () => { e.classList.toggle('past', e.scrollTop > 1); e.classList.toggle('more', e.id === 'nav' && e.scrollTop + e.clientHeight < e.scrollHeight - 1); };
  e.addEventListener('scroll', edges, { passive: true }); new ResizeObserver(edges).observe(e); new MutationObserver(edges).observe(e, { childList: true, subtree: true });
}
$('#info').onclick = () => { page = ''; view = 'about'; render(); };
$('#log').onclick = () => { page = ''; view = 'journal'; render(); };
$('#prefs').onclick = () => { page = ''; view = 'settings'; render(); };
async function importFiles() {
  const n = await call('import_rdp');
  if (n) { await reload(); toast(`Добавлено: ${n}. Пароли введите при первом подключении.`); }
}

/* ---------- Запуск ---------- */
function theme() { dress(settings); }
lightWindows.onchange = theme;
async function reload() {
  const s = await invoke('snapshot');
  profiles = s.profiles; groups = s.groups; sets = s.sets; spots = s.spots; jumpReady = s.jump_ready; settings = s.settings; version = s.version;
  theme(); render();
  return s;
}

$('#add').onclick = () => edit();
$('#off').onclick = () => { page = ''; for (const p of opened()) close(p.id); render(); };
$('#fold').onclick = () => { settings.rail = !settings.rail; saveSettings(); render(); };
$('#tray').onclick = () => invoke('hide');
$('#min').onclick = () => win.minimize(); $('#max').onclick = () => win.toggleMaximize(); $('#close').onclick = () => win.close();
new ResizeObserver(sync).observe($('#stage')); new ResizeObserver(sync).observe(document.body);
addEventListener('contextmenu', e => { if (!e.target.closest('input, textarea')) e.preventDefault(); });
addEventListener('keydown', e => { if (e.key === 'F5' || e.ctrlKey && e.key === 'r') e.preventDefault(); if (e.ctrlKey && e.code === 'KeyF') { e.preventDefault(); $('#page > header input')?.focus(); } });

/* Каждую секунду меняются только подписи, без перерисовки. */
setInterval(() => {
  for (const e of document.querySelectorAll('[data-label]')) { const p = find(e.dataset.label); if (p) { const t = label(p); if (e.textContent !== t) e.textContent = t; } }
  for (const e of document.querySelectorAll('[data-wait]')) { const s = sessions.get(e.dataset.wait); if (s) e.textContent = wait(s); }
}, 500);

function hotkey(id, from) {
  if (document.querySelector('dialog[open]')) return;
  const list = opened(), at = list.findIndex(p => p.id === (from ?? page));
  if (id <= 9) { if (profiles[id - 1]) select(profiles[id - 1].id); }
  else if (id === 22) setFull(!full);
  else if (id === 23) select('');
  else if (list.length) select(list[(at + (id === 21 ? 1 : at < 0 ? 0 : -1) + list.length) % list.length].id);
}

(async () => {
  let key = '';
  await listen('sessions', ({ payload }) => {
    const known = new Set(payload.map(s => s.id));
    for (const id of sessions.keys()) if (!known.has(id) && (sessions.get(id).phase !== 'connecting' || !find(id))) sessions.delete(id);
    for (const s of payload) if (find(s.id)) sessions.set(s.id, { ...s, retryAt: Date.now() + s.retryIn });
    const next = JSON.stringify(payload.map(s => [s.id, s.phase, s.note, s.attempt, s.detached, s.vpn]));
    if (next !== key) { key = next; render(); }
    // Имена сервера приходят позже формы. Саму форму не трогаем: в ней уже могут набирать.
    for (const e of document.querySelectorAll('[data-names]')) if (!e.firstChild) e.replaceChildren(...names(find(e.dataset.names), sessions.get(e.dataset.names)));
  });
  await listen('shot', ({ payload: [id, url] }) => {
    shots.set(id, url);
    if (!page) return view ? undefined : renderHome();
    const back = document.querySelector(`[data-desk="${id}"] .back`);
    if (back) back.style.backgroundImage = `url(${url})`;
  });
  await listen('active', ({ payload }) => { if (page && page !== payload && find(payload)) { page = payload; render(); } });
  await listen('update', ({ payload }) => { if (update.found?.version !== payload.version) toast(`Вышла версия ${payload.version}. Установить можно в разделе «О программе».`); update.found = payload; redraw(); });
  await listen('update-progress', ({ payload }) => { update.percent = payload; redraw(); });
  await listen('screens', async () => { screens = await invoke('screens'); render(); });
  await listen('learned', reload);
  await listen('journal', () => { if (view === 'journal' && !page) renderJournal(); });
  await listen('notice', ({ payload }) => toast(payload, true));
  await listen('attached', ({ payload }) => { const s = sessions.get(payload); if (!s) return; s.detached = false; openSet.busy ? render() : select(payload); });
  await listen('go', ({ payload }) => { document.querySelectorAll('dialog[open]').forEach(d => d.close()); if (find(payload)) select(payload); });
  await listen('open-set', ({ payload }) => { document.querySelectorAll('dialog[open]').forEach(d => d.close()); const s = sets.find(s => s.id === payload); if (s) openSet(s); });
  await listen('open-group', ({ payload }) => openGroup(payload));
  await listen('close', ({ payload }) => close(payload));
  await listen('off', () => $('#off').click());
  await listen('reach', ({ payload }) => { reach = payload; if (!page && !view) renderHome(); });
  await listen('settings', ({ payload }) => { settings = payload; theme(); for (const e of document.querySelectorAll('[data-set]')) e.checked = settings[e.dataset.set]; for (const e of document.querySelectorAll('[data-pick]')) e.value = settings[e.dataset.pick]; if (full) render(); });
  await listen('hotkey', ({ payload }) => hotkey(...payload));
  await listen('reveal', ({ payload }) => { document.body.classList.toggle('reveal', payload && full && !settings.bar_pin); renderBar(); sync(); });
  reach = await invoke('reach'); hasVpn = await invoke('has_vpn'); screens = await invoke('screens');
  const s = await reload();
  await invoke('ready');
  const start = profiles.filter(p => p.autostart || settings.restore && s.open.includes(p.id));
  for (const p of start) open(p.id);
  if (start.length === 1) select(start[0].id);
})();
