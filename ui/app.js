const { invoke } = window.__TAURI__.core, { listen } = window.__TAURI__.event;
const win = window.__TAURI__.window.getCurrentWindow();
const $ = s => document.querySelector(s);

let profiles = [], settings = {}, page = '', full = false, view = ''; // view: '', 'about' или 'settings', когда не выбрано подключение
let version = '';
const sessions = new Map(), shots = new Map();

const ICONS = {
  home: 'M4 5h7v6H4zM13 5h7v6h-7zM4 13h7v6H4zM13 13h7v6h-7z', desk: 'M3 5h18v11H3zM9 20h6M12 16v4', edit: 'M4 20l1-4L16 5l3 3L8 19zM14 7l3 3',
  tiles: 'M4 5h7v14H4zM13 5h7v6h-7zM13 13h7v6h-7z', pop: 'M13 5h6v6M19 5l-8 8M17 14v5H5V7h5', full: 'M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5',
  keys: 'M3 7h18v10H3zM7 14h10M7 10.500h.01M11 10.500h.01M15 10.500h.01', off: 'M12 4v8M6.600 7.500a8 8 0 1 0 10.800 0', x: 'M6 6l12 12M18 6L6 18',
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

const find = id => profiles.find(p => p.id === id);
const opened = () => profiles.filter(p => sessions.has(p.id));
const initials = name => { const w = name.trim().split(/[\s._-]+/).filter(Boolean); return ((w[0]?.[0] ?? '?') + (w[1]?.[0] ?? w[0]?.[1] ?? '')).toUpperCase(); };
const look = s => !s ? '' : { connected: 'on', connecting: 'busy', waiting: 'busy', password: 'bad', stopped: 'bad' }[s.phase];
const plural = (n, a, b, c) => n % 10 === 1 && n % 100 !== 11 ? a : n % 10 >= 2 && n % 10 <= 4 && (n % 100 < 12 || n % 100 > 14) ? b : c;
const left = s => Math.max(1, Math.ceil((s.retryAt - Date.now()) / 1000));

function label(p) {
  const s = sessions.get(p.id);
  if (!s) return p.port === 3389 ? p.host : `${p.host}:${p.port}`;
  if (s.phase === 'connected') return 'Подключено' + (s.rtt > 0 ? `, ${s.rtt} мс` : '') + (s.detached ? ', в своём окне' : '');
  if (s.phase === 'waiting') return `Нет связи, повтор через ${left(s)} с`;
  if (s.phase === 'connecting') return s.attempt ? 'Переподключение…' : 'Подключение…';
  return s.phase === 'password' ? 'Нужен пароль' : 'Отключено';
}

function toast(text) {
  const t = $('#toast'); t.textContent = text; t.hidden = false;
  clearTimeout(toast.t); toast.t = setTimeout(() => t.hidden = true, 5000);
}
const call = (cmd, args) => invoke(cmd, args).catch(e => { toast(String(e)); throw e; });

/* ---------- Действия ---------- */
function select(id) {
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
const act = (id, what) => invoke('act', { id, what });
function setFull(on) {
  if (on && !page) return;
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
  if (full && !page) return setFull(false);
  document.body.classList.toggle('rail', settings.rail);
  renderNav(); renderBar();
  $('#page').hidden = !!page; $('#stage').hidden = !page;
  $('#info').classList.toggle('sel', view === 'about' && !page); $('#prefs').classList.toggle('sel', view === 'settings' && !page);
  page ? renderStage() : view === 'about' ? renderAbout() : view === 'settings' ? renderSettings() : renderHome();
  sync();
}

function renderNav() {
  const item = p => {
    const e = h('div', { class: `item ${look(sessions.get(p.id))} ${page === p.id ? 'sel' : ''}`, 'data-hue': p.hue, 'data-id': p.id, tabindex: 0, role: 'button', draggable: 'true', title: settings.rail ? `${p.name}\n${label(p)}` : null,
      onclick: () => select(p.id), onkeydown: e => { if (e.key === 'Enter' && e.target === e.currentTarget) select(p.id); },
      ondragstart: e => { e.dataTransfer.setData('text/plain', p.id); e.dataTransfer.effectAllowed = 'move'; renderNav.drag = p.id; },
      ondragend: () => { renderNav.drag = null; render(); },
      ondragover: e => { if (renderNav.drag) { e.preventDefault(); e.currentTarget.classList.add('drop'); } }, ondragleave: e => e.currentTarget.classList.remove('drop'),
      ondrop: e => { e.preventDefault(); move(renderNav.drag, p.id); },
    }, h('div', { class: 'ico' }, initials(p.name)), h('div', { class: 'txt' }, h('b', {}, p.name), h('span', { 'data-label': p.id }, label(p))),
      tool('edit', 'Изменить', () => edit(p)), sessions.has(p.id) && tool('off', 'Отключить', () => close(p.id)));
    return e;
  };
  if (renderNav.drag) return;
  $('#nav').replaceChildren(
    h('div', { class: `item home ${page || view ? '' : 'sel'}`, tabindex: 0, role: 'button', onclick: () => select(''), onkeydown: e => { if (e.key === 'Enter') select(''); }, title: settings.rail ? 'Обзор' : null }, h('div', { class: 'ico' }, icon('home')), h('div', { class: 'txt' }, h('b', {}, 'Обзор'))),
    h('div', { class: 'sep' }), ...profiles.map(item));
}
function move(id, before) {
  if (!id || id === before) return;
  const from = profiles.findIndex(p => p.id === id), to = profiles.findIndex(p => p.id === before);
  const [p] = profiles.splice(from, 1);
  profiles.splice(to, 0, p);
  call('reorder', { ids: profiles.map(p => p.id) });
}

function renderBar() {
  const p = find(page), s = sessions.get(page), up = [...sessions.values()].filter(s => s.phase === 'connected').length;
  if (full) $('#head').replaceChildren(...opened().map(x => h('button', { class: `chip ${x.id === page ? 'sel' : ''}`, 'data-hue': x.hue, onclick: () => select(x.id) }, x.name)));
  else if (p) $('#head').replaceChildren(h('b', {}, p.name), h('span', { 'data-label': p.id }, label(p)));
  else $('#head').replaceChildren(h('span', {}, up ? `${up} ${plural(up, 'подключение активно', 'подключения активны', 'подключений активно')}` : 'Нет активных подключений'));
  const live = s?.phase === 'connected';
  $('#acts').replaceChildren(...[
    p && opened().length > 1 && tool('tiles', 'Все рядом', () => setTiles(!settings.tiles), settings.tiles),
    live && tool('keys', 'Отправить Ctrl+Alt+Del', () => act(page, 'cad')),
    s && !full && (s.detached ? tool('pop', 'Вернуть в это окно', () => act(page, 'attach')) : tool('pop', 'Открыть в отдельном окне', () => act(page, 'detach'))),
    p && s && tool('full', full ? 'Выйти из полного экрана (Ctrl+Alt+Enter)' : 'Во весь экран (Ctrl+Alt+Enter)', () => setFull(!full)),
    s && tool('off', 'Отключить', () => close(page)),
  ].filter(Boolean));
}

function renderHome() {
  if (!profiles.length) return $('#page').replaceChildren(h('div', { class: 'nothing' }, icon('desk'), h('h1', {}, 'Добавьте первый компьютер'),
    h('p', {}, 'Нужны адрес, логин и пароль. Если у вас уже есть файлы .rdp, их можно импортировать.'),
    h('div', {}, h('button', { class: 'primary', onclick: () => edit() }, 'Добавить подключение'), h('button', { onclick: importFiles }, 'Импорт .rdp'))));
  const up = [...sessions.values()].filter(s => s.phase === 'connected').length;
  const card = p => {
    const shot = sessions.has(p.id) && shots.get(p.id);
    const view = h('div', { class: `view ${shot ? 'has' : ''}` }, icon('desk'));
    if (shot) view.style.backgroundImage = `url(${shot})`;
    return h('article', { class: `card ${look(sessions.get(p.id))}`, 'data-hue': p.hue, tabindex: 0, onclick: () => select(p.id), onkeydown: e => { if (e.key === 'Enter' && e.target === e.currentTarget) select(p.id); } }, view,
      h('footer', {}, h('i', { class: 'dot' }), h('div', { class: 'txt' }, h('b', {}, p.name), h('span', { 'data-label': p.id }, label(p))),
        tool('edit', 'Изменить', () => edit(p)), sessions.has(p.id) && tool('off', 'Отключить', () => close(p.id))));
  };
  $('#page').replaceChildren(
    h('header', {}, h('div', {}, h('h1', {}, up ? `Открыто ${up} ${plural(up, 'рабочий стол', 'рабочих стола', 'рабочих столов')}` : 'Рабочие столы'), h('p', {}, 'Нажмите на компьютер, чтобы подключиться или вернуться к нему.')), h('button', { class: 'primary', onclick: () => edit() }, 'Добавить')),
    h('div', { class: 'cards' }, ...profiles.map(card)));
}

/* ---------- Настройки ---------- */
const setting = (name, value) => { settings[name] = value; saveSettings(); };
function toggle(name, title, note) {
  const box = h('input', { type: 'checkbox', role: 'switch', onchange: e => setting(name, e.target.checked) }); box.checked = settings[name];
  return h('label', { class: 'opt' }, h('span', {}, h('b', {}, title), note && h('small', {}, note)), box);
}
function renderSettings() {
  // Соседние сеансы обновляются постоянно, а набранное здесь пропасть не должно.
  const key = JSON.stringify(profiles.map(p => [p.id, p.name, p.host, p.port, p.hue]));
  if ($('#page .prefs') && renderSettings.key === key) return;
  renderSettings.key = key;
  const themes = h('div', { class: 'themes', role: 'radiogroup', 'aria-label': 'Тема' }, ...[['auto', 'Как в Windows'], ['light', 'Светлая'], ['dark', 'Тёмная']].map(([id, name]) =>
    h('button', { role: 'radio', 'data-id': id, 'aria-checked': String(settings.theme === id), onclick: e => {
      setting('theme', id); theme();
      for (const b of e.currentTarget.parentNode.children) b.setAttribute('aria-checked', String(b.dataset.id === id));
    } }, h('i', { class: `mini ${id}` }), name)));
  const keys = [[['Ctrl', 'Alt', '1…9'], 'Подключение по номеру в списке'], [['Ctrl', 'Alt', '← →'], 'Соседнее открытое подключение'], [['Ctrl', 'Alt', 'Enter'], 'Во весь экран и обратно'], [['Ctrl', 'Alt', 'Home'], 'Обзор'], [['Ctrl', 'Alt', 'End'], 'Ctrl+Alt+Del на удалённом компьютере']];
  $('#page').replaceChildren(h('div', { class: 'about prefs' },
    h('h1', {}, 'Настройки'),
    h('section', {}, h('h2', {}, 'Логины и пароли'), h('p', { class: 'lead' }, 'С ними программа входит сама. Если сервер требует вводить пароль вручную, они появятся в подсказке рядом с окном Windows. Пароли хранит диспетчер учётных данных Windows.'),
      profiles.length ? h('div', {}, ...profiles.map(login)) : h('p', {}, 'Подключений пока нет.'),
      h('div', { class: 'row' }, h('button', { onclick: () => edit() }, 'Добавить подключение'), h('button', { class: 'quiet', onclick: importFiles }, 'Импорт файлов .rdp'))),
    h('section', {}, h('h2', {}, 'Тема'), themes),
    h('section', {}, h('h2', {}, 'Работа'),
      toggle('restore', 'Открывать прошлые подключения при запуске'),
      toggle('grab_keys', 'Передавать Alt+Tab и клавишу Win на удалённый компьютер', 'Действует со следующего подключения'),
      toggle('auto_update', 'Обновлять программу автоматически', 'Ставит новую версию, когда окно свёрнуто и ничего не открыто')),
    h('section', {}, h('h2', {}, 'Горячие клавиши'), toggle('hotkeys', 'Включить', 'Работают, пока открыто окно программы или рабочий стол'),
      h('dl', { class: 'keys' }, ...keys.flatMap(([k, what]) => [h('dt', {}, ...k.map(x => h('kbd', {}, x))), h('dd', {}, what)])))));
}
/* Строка с логином и паролем одного подключения. */
function login(p) {
  const user = h('input', { value: p.user, autocomplete: 'off', spellcheck: 'false', placeholder: 'user или DOMAIN\\user', 'aria-label': 'Логин' });
  const pass = h('input', { type: 'password', autocomplete: 'new-password', 'aria-label': 'Пароль' });
  const eye = h('button', { type: 'button', class: 'quiet', onclick: () => { const on = pass.type === 'password'; pass.type = on ? 'text' : 'password'; eye.textContent = on ? 'Скрыть' : 'Показать'; } }, 'Показать');
  const save = h('button', { class: 'primary' }, 'Сохранить'), forget = h('button', { type: 'button', class: 'danger ghost', onclick: () => store('') }, 'Удалить пароль');
  const state = h('span', { class: 'state' }), now = () => find(p.id) ?? p;
  const mark = () => {
    const { saved, user: was } = now();
    pass.placeholder = saved ? 'Сохранён' : 'Не задан';
    state.textContent = saved ? 'Пароль сохранён' : 'Пароль не задан'; state.classList.toggle('ok', saved);
    save.hidden = !pass.value && user.value.trim() === was; eye.hidden = !pass.value; forget.hidden = !saved || !!pass.value;
  };
  const store = async password => {
    const { saved, ...profile } = now();
    await call('save_profile', { profile: { ...profile, user: user.value.trim() }, password });
    pass.value = ''; pass.type = 'password'; eye.textContent = 'Показать';
    profiles = (await invoke('snapshot')).profiles;
    user.value = now().user; mark();
    const s = sessions.get(p.id);
    if (password !== '' && s && ['password', 'stopped'].includes(s.phase)) open(p.id);
    toast(password === '' ? `Пароль для «${p.name}» удалён` : `Сохранено для «${p.name}»` + (s?.phase === 'connected' ? '. Подействует при следующем подключении.' : ''));
  };
  const row = h('form', { class: 'login', 'data-hue': p.hue, oninput: mark, onsubmit: e => { e.preventDefault(); if (!save.hidden) store(pass.value || null).catch(() => {}); } },
    h('div', { class: 'who' }, h('div', { class: 'ico' }, initials(p.name)), h('div', { class: 'txt' }, h('b', {}, p.name), h('span', {}, p.port === 3389 ? p.host : `${p.host}:${p.port}`)), state),
    h('div', { class: 'cols two' }, h('label', {}, 'Логин', user), h('label', {}, 'Пароль', pass)), h('div', { class: 'row' }, save, eye, forget));
  mark();
  return row;
}

/* ---------- О программе ---------- */
const update = { found: null, busy: '', percent: null, note: '' };
function renderAbout() {
  const f = update.found, go = h('button', { class: f ? 'primary' : '', disabled: !!update.busy, onclick: runUpdate }, f ? 'Установить' : 'Проверить');
  const state = update.busy === 'check' ? 'Проверяю…' : update.busy === 'install' ? (update.percent == null ? 'Скачиваю…' : `Скачиваю, ${update.percent}%`) : f ? `Доступна версия ${f.version}` : update.note || `Установлена версия ${version}`;
  const auto = h('input', { type: 'checkbox', onchange: e => { settings.auto_update = e.target.checked; saveSettings(); } }); auto.checked = settings.auto_update;
  const logo = document.querySelector('.brand svg').cloneNode(true), link = (what, text) => h('button', { onclick: () => invoke('open_link', { what }) }, text);
  const day = d => new Date(`${d}T12:00`).toLocaleDateString('ru', { day: 'numeric', month: 'long', year: 'numeric' });
  const top = $('#page').scrollTop;
  $('#page').replaceChildren(h('div', { class: 'about' },
    h('section', { class: 'top' }, logo, h('div', {}, h('h1', {}, 'MultiRDP'), h('p', {}, `Версия ${version}. Несколько удалённых рабочих столов в одном окне.`)),
      h('div', { class: 'row' }, link('home', 'Страница на GitHub'), link('issues', 'Сообщить о проблеме'))),
    h('section', { class: 'upd' }, h('div', {}, h('b', {}, 'Обновления'), h('p', {}, state), f && opened().length ? h('p', {}, 'Программа перезапустится, открытые столы отключатся. Работа на серверах сохранится.') : null), go,
      h('label', { class: 'check' }, auto, 'Проверять каждые 6 часов и ставить, когда окно свёрнуто и ничего не открыто')),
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
      h('header', { onclick: () => select(p.id), ondblclick: () => setTiles(false) }, h('i', { class: 'dot' }), h('b', {}, p.name), tool('x', 'Отключить', () => close(p.id))),
      h('div', { class: 'desk', 'data-desk': p.id }, back, live ? null : message(p, s)));
  }));
  stage.querySelector('[data-focus]')?.focus();
}
const shown = () => { const open = opened().filter(p => p.id === page || !sessions.get(p.id).detached); return settings.tiles && open.length > 1 ? open.slice(0, 9) : [find(page)].filter(Boolean); };
const stageKey = () => shown().map(p => p.id + sessions.get(p.id)?.phase + sessions.get(p.id)?.detached + (p.id === page)).join();

function message(p, s) {
  const say = (...kids) => h('div', { class: 'say' }, ...kids), row = (...kids) => h('div', { class: 'row' }, ...kids);
  const again = text => h('button', { class: 'primary', onclick: () => act(p.id, 'retry') }, text), stop = h('button', { class: 'quiet', onclick: () => close(p.id) }, 'Отключить');
  const thin = !p.slow && h('button', { class: 'quiet', title: 'Меньше трафика и терпеливее к задержкам', onclick: () => thrifty(p) }, 'Сеть медленная');
  if (!s) return say(h('h2', {}, p.name), h('p', {}, label(p)), row(h('button', { class: 'primary', onclick: () => open(p.id) }, 'Подключиться')));
  if (s.detached) return say(h('h2', {}, 'Открыт в отдельном окне'), row(h('button', { class: 'primary', onclick: () => act(p.id, 'focus') }, 'Показать окно'), h('button', { class: 'quiet', onclick: () => act(p.id, 'attach') }, 'Вернуть сюда')));
  if (s.phase === 'connecting') return say(h('div', { class: 'ring' }), h('h2', {}, s.attempt ? 'Переподключение…' : 'Подключение…'), h('p', {}, s.note || (p.slow ? `${p.host}. На медленной сети это может занять минуту.` : p.host)), row(...[thin, stop].filter(Boolean)));
  if (s.phase === 'waiting') return say(h('div', { class: 'ring' }), h('h2', {}, s.note), h('p', { 'data-wait': p.id }, wait(s)), row(...[again('Подключиться сейчас'), thin, stop].filter(Boolean)));
  if (s.phase === 'password') {
    const form = h('form', { 'data-id': p.id, onsubmit: e => { e.preventDefault(); const f = e.target; call('password', { id: p.id, user: f.user.value.trim(), password: f.pass.value, remember: f.keep.checked }).then(reload); } },
      h('label', {}, 'Логин', h('input', { name: 'user', value: p.user, autocomplete: 'off', spellcheck: 'false' })),
      h('label', {}, 'Пароль', h('input', { name: 'pass', type: 'password', autocomplete: 'off', 'data-focus': p.id === page })),
      h('label', { class: 'check' }, h('input', { name: 'keep', type: 'checkbox', checked: true }), 'Запомнить пароль'), row(h('button', { class: 'primary' }, 'Подключиться'), h('button', { type: 'button', class: 'quiet', onclick: () => close(p.id) }, 'Отмена')));
    return say(h('h2', {}, 'Вход на компьютер'), h('p', { class: s.note ? 'wrong' : '' }, s.note || p.host), form);
  }
  return say(h('h2', {}, 'Отключено'), h('p', {}, s.note), row(again('Подключиться снова'), h('button', { class: 'quiet', onclick: () => edit(p) }, 'Изменить'), h('button', { class: 'quiet', onclick: () => close(p.id) }, 'Закрыть')));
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

let editing;
function edit(p) {
  editing = p ?? { host: '', port: 3389, name: '', user: '', gateway: '', hue: profiles.length % 6, clipboard: true, drives: false, printers: false, audio: 'local', verify: 'ask', admin: false, autostart: false, slow: false };
  const d = $('#edit'), f = d.querySelector('form');
  d.querySelector('h2').textContent = p ? 'Изменить подключение' : 'Новое подключение';
  d.querySelector('.wrong').hidden = true; d.querySelector('details').open = false; $('#drop').hidden = !p;
  for (const e of f.elements) if (e.name && e.name !== 'password') e.type === 'checkbox' ? e.checked = editing[e.name] : e.value = editing[e.name];
  f.password.value = ''; f.password.placeholder = p?.saved ? 'Сохранён, можно не вводить' : 'Можно ввести позже';
  hues(editing.hue);
  dialog(d); f.host.focus();
}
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
    const id = await invoke('save_profile', { profile, password: f.password.value || null });
    await reload(); $('#edit').close();
    if (!editing.id) { if (view !== 'settings') select(id); }
    else if (sessions.has(id) && sessions.get(id).phase !== 'connected') open(id);
    else if (sessions.has(id)) toast('Изменения подействуют при следующем подключении');
  } catch (err) { fail(String(err)); }
};
$('#drop').onclick = () => {
  const c = $('#confirm'), p = editing;
  c.querySelector('h2').textContent = `Удалить «${p.name}»?`;
  c.querySelector('.sub').textContent = 'Сохранённый пароль тоже будет удалён. На удалённом компьютере ничего не изменится.';
  c.onclose = async () => { if (c.returnValue !== 'yes') return; $('#edit').close(); sessions.delete(p.id); shots.delete(p.id); await call('remove_profile', { id: p.id }); reload(); };
  c.returnValue = ''; dialog(c);
};
$('#info').onclick = () => { page = ''; view = 'about'; render(); };
$('#prefs').onclick = () => { page = ''; view = 'settings'; render(); };
async function importFiles() {
  const n = await call('import_rdp');
  if (n) { await reload(); toast(`Добавлено: ${n}. Пароли введите при первом подключении.`); }
}

/* ---------- Запуск ---------- */
const light = matchMedia('(prefers-color-scheme: light)');
function theme() { document.documentElement.dataset.theme = settings.theme === 'auto' ? (light.matches ? 'light' : 'dark') : settings.theme; }
light.onchange = theme;
async function reload() {
  const s = await invoke('snapshot');
  profiles = s.profiles; settings = s.settings; version = s.version;
  theme(); render();
  return s;
}

$('#add').onclick = () => edit();
$('#off').onclick = () => { page = ''; for (const p of opened()) close(p.id); render(); };
$('#fold').onclick = () => { settings.rail = !settings.rail; saveSettings(); render(); };
$('#min').onclick = () => win.minimize(); $('#max').onclick = () => win.toggleMaximize(); $('#close').onclick = () => win.close();
new ResizeObserver(sync).observe($('#stage')); new ResizeObserver(sync).observe(document.body);
addEventListener('contextmenu', e => { if (!e.target.closest('input')) e.preventDefault(); });
addEventListener('keydown', e => { if (e.key === 'F5' || e.ctrlKey && e.key === 'r') e.preventDefault(); });

/* Каждую секунду меняются только подписи, без перерисовки. */
setInterval(() => {
  for (const e of document.querySelectorAll('[data-label]')) { const p = find(e.dataset.label); if (p) { const t = label(p); if (e.textContent !== t) e.textContent = t; } }
  for (const e of document.querySelectorAll('[data-wait]')) { const s = sessions.get(e.dataset.wait); if (s) e.textContent = wait(s); }
}, 500);

function hotkey(id) {
  if (document.querySelector('dialog[open]')) return;
  const list = opened(), at = list.findIndex(p => p.id === page);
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
    const next = JSON.stringify(payload.map(s => [s.id, s.phase, s.note, s.attempt, s.detached]));
    if (next !== key) { key = next; render(); }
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
  await listen('hotkey', ({ payload }) => hotkey(payload));
  await listen('reveal', ({ payload }) => { document.body.classList.toggle('reveal', payload && full); renderBar(); sync(); });
  const s = await reload();
  await invoke('ready');
  const start = profiles.filter(p => p.autostart || settings.restore && s.open.includes(p.id));
  for (const p of start) open(p.id);
  if (start.length === 1) select(start[0].id);
})();
