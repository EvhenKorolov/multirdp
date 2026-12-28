/* Виджет: то же состояние, что в главном окне. Нажатие открывает рабочий стол. */
const { invoke } = window.__TAURI__.core, { listen } = window.__TAURI__.event;
const $ = s => document.querySelector(s);
let profiles = [], groups = [], settings = {}, sessions = new Map(), shots = {}, reach = {};

const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
const initials = name => { const w = name.trim().split(/[\s._&,()-]+/).filter(Boolean); return ((w[0]?.[0] ?? '?') + (w[1]?.[0] ?? w[0]?.[1] ?? '')).toUpperCase(); };
const look = s => !s ? '' : { connected: 'on', connecting: 'busy', waiting: 'busy', password: 'bad', stopped: 'bad' }[s.phase];
function label(p) {
  const s = sessions.get(p.id);
  if (!s) return reach[p.id] === false ? 'Не отвечает' : reach[p.id] ? 'Доступен' : p.host;
  if (s.phase === 'connected') return 'Подключено' + (s.rtt > 0 ? `, ${s.rtt} мс` : '');
  return { connecting: 'Подключение…', waiting: 'Нет связи, пробую снова', password: 'Нужен пароль' }[s.phase] ?? 'Отключено';
}

let last = '';
function draw() {
  const list = profiles.filter(p => !settings.widget_open_only || sessions.has(p.id));
  const up = [...sessions.values()].filter(s => s.phase === 'connected').length;
  const key = JSON.stringify([groups, list.map(p => [p.id, p.name, p.hue, p.group, p.favorite, label(p), look(sessions.get(p.id)), settings.widget_tiles && shots[p.id]?.length]), settings]);
  if (key === last) return;
  last = key;
  $('header b').textContent = up ? `Подключено: ${up}` : 'Нет подключений';
  $('#mode').title = settings.widget_tiles ? 'Показать списком' : 'Показать картинки столов';
  $('#mode path').setAttribute('d', settings.widget_tiles ? 'M5 7h14M5 12h14M5 17h14' : 'M4 5h16v6H4zM4 14h16v5H4z');
  for (const e of [$('header'), $('header b')]) e.toggleAttribute('data-tauri-drag-region', !settings.widget_lock);
  const row = p => {
    const box = el('button', `w ${look(sessions.get(p.id))}`), txt = el('div', 'txt');
    box.dataset.hue = p.hue; box.title = `Перейти: ${p.name}`;
    box.onclick = () => invoke('go', { id: p.id });
    txt.append(el('b', '', p.name), el('span', '', label(p)));
    if (settings.widget_tiles && sessions.has(p.id) && shots[p.id]) {
      const pic = el('div', 'pic'); pic.style.backgroundImage = `url(${shots[p.id]})`;
      box.classList.add('big'); box.append(pic);
    }
    const line = el('div', 'ln'); line.append(el('div', 'ico', initials(p.name)), txt); box.append(line);
    return box;
  };
  const of = id => list.filter(p => !p.favorite && p.group === id), fav = list.filter(p => p.favorite);
  $('main').replaceChildren(...(fav.length ? [el('div', 'cap', 'Избранное'), ...fav.map(row)] : []), ...list.filter(p => !p.favorite && !groups.some(g => g.id === p.group)).map(row), ...groups.flatMap(g => of(g.id).length ? [el('div', 'cap', g.name), ...of(g.id).map(row)] : []));
  if (!list.length) $('main').append(el('p', '', profiles.length ? 'Открытых столов нет' : 'Добавьте подключение в главном окне'));
  // Меряем сам список, а не окно, иначе после короткого списка окно не сжалось бы.
  const main = $('main'); main.style.flex = 'none'; const height = $('header').offsetHeight + main.offsetHeight; main.style.flex = '';
  invoke('widget_size', { height });
}
const save = patch => invoke('save_settings', { settings: { ...settings, ...patch } });
$('#x').onclick = () => save({ widget: false });
$('#mode').onclick = () => save({ widget_tiles: !settings.widget_tiles });
addEventListener('contextmenu', e => { e.preventDefault(); invoke('widget_menu'); });
/* Цвет текста зависит от того, что видно сквозь стекло, а не от темы. */
const shade = dark => { document.documentElement.dataset.theme = dark ? 'dark' : 'light'; };
/* Волна по стеклу, когда стол подключился или потерял связь. */
function wave(next) {
  for (const [id, s] of next) {
    const was = sessions.get(id)?.phase;
    if (was && was !== s.phase && (s.phase === 'connected' || was === 'connected')) return invoke('widget_wave', { good: s.phase === 'connected' });
  }
}

async function load() { const s = await invoke('snapshot'); profiles = s.profiles; groups = s.groups; settings = s.settings; draw(); }
(async () => {
  await listen('sessions', ({ payload }) => { const next = new Map(payload.map(s => [s.id, s])); wave(next); sessions = next; draw(); });
  await listen('shot', ({ payload: [id, url] }) => { shots[id] = url; last = settings.widget_tiles ? '' : last; draw(); });
  await listen('reach', ({ payload }) => { reach = payload; draw(); });
  await listen('settings', ({ payload }) => { settings = payload; draw(); });
  await listen('profiles', load);
  await listen('glass', ({ payload }) => shade(payload));
  shade(await invoke('glass_dark'));
  reach = await invoke('reach'); shots = await invoke('shots');
  await load();
})();
