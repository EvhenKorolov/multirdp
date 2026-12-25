const { invoke } = window.__TAURI__.core;
const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text) e.textContent = text; return e; };
const button = (text, onclick) => { const b = el('button', '', text); b.onclick = () => onclick(b).catch(e => b.textContent = String(e)); return b; };
async function copy(b, id, password) {
  await invoke('hint_copy', { id, password });
  b.textContent = 'Скопировано'; clearTimeout(b.t); b.t = setTimeout(() => b.textContent = 'Скопировать', 2000);
}
const DOTS = '••••••••';
async function draw() {
  const list = await invoke('hint_list');
  document.querySelector('main').replaceChildren(...list.map(p => {
    const card = el('section'), user = el('div', 'pair'), pass = el('div', 'pair'), secret = el('code', '', DOTS);
    user.append(el('span', '', 'Логин'), el('code', '', p.user), button('Скопировать', b => copy(b, p.id, false)));
    const eye = button('Показать', async b => { const on = secret.textContent === DOTS; secret.textContent = on ? await invoke('hint_password', { id: p.id }) : DOTS; b.textContent = on ? 'Скрыть' : 'Показать'; fit(); });
    eye.className = 'quiet';
    const top = el('span', '', 'Пароль'); top.append(eye);
    const c = button('Скопировать', b => copy(b, p.id, true)); c.className = 'primary';
    pass.append(top, secret, c);
    card.append(el('h2', '', p.name), ...(p.name === p.host ? [] : [el('small', '', p.host)]), user, pass);
    return card;
  }));
  fit();
}
const fit = () => invoke('hint_size', { height: [...document.body.children].reduce((a, e) => a + e.getBoundingClientRect().height, 0) + 2 });
document.querySelector('#x').onclick = () => invoke('hint_close');
window.__TAURI__.event.listen('hints', draw);
invoke('snapshot').then(({ settings: { theme } }) => { document.documentElement.dataset.theme = theme === 'auto' ? (matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark') : theme; });
draw();
