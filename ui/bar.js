/* Панель одного стола. Какого именно, видно по имени окна. */
const { invoke } = window.__TAURI__.core, { listen } = window.__TAURI__.event;
const $ = s => document.querySelector(s), id = window.__TAURI__.window.getCurrentWindow().label.slice(4);
document.querySelectorAll('button').forEach(b => b.onclick = () => invoke('bar', { id, what: b.dataset.do }));
function setup(s) {
  document.documentElement.dataset.theme = s.theme === 'auto' ? (matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark') : s.theme;
  const pin = $('[data-do=pin]'), text = s.bar_pin ? 'Открепить: панель будет выезжать у верхнего края' : 'Закрепить панель вверху экрана';
  pin.setAttribute('aria-pressed', String(s.bar_pin)); pin.title = text; pin.setAttribute('aria-label', text);
}
async function load() {
  const s = await invoke('snapshot'), p = s.profiles.find(p => p.id === id), t = $('.tag');
  setup(s.settings);
  if (!p) return;
  $('b').textContent = $('b').title = p.name;
  t.hidden = !MARKS[p.mark]; t.className = `tag ${p.mark}`; t.textContent = MARKS[p.mark] ?? '';
}
const count = async () => { $('[data-do=screen]').hidden = (await invoke('screens')).length < 2; };
listen('settings', ({ payload }) => setup(payload)); listen('profiles', load); listen('screens', count);
load(); count();
