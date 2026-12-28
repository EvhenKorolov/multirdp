/* Оформление, общее для всех окон: тема и стекло поверх обоев рабочего стола. */
const lightWindows = matchMedia('(prefers-color-scheme: light)');
let paperAt = 0;
function dress(s) {
  const root = document.documentElement;
  root.dataset.theme = s.theme === 'auto' ? (lightWindows.matches ? 'light' : 'dark') : s.theme;
  root.toggleAttribute('data-glass', s.glass);
  if (s.glass) paper();
  if (document.getElementById('side')) window.__TAURI__.core.invoke('frame', { glass: s.glass, dark: root.dataset.theme === 'dark' }).catch(() => {});
}
/* Обои меняются редко: проверяем, когда окно снова на виду, но не чаще раза в 10 секунд. */
async function paper() {
  if (paperAt && Date.now() - paperAt < 10000) return;
  paperAt = Date.now();
  const url = await window.__TAURI__.core.invoke('wallpaper').catch(() => null);
  if (url) document.documentElement.style.setProperty('--paper', `url(${url})`); else document.documentElement.style.removeProperty('--paper');
}
addEventListener('focus', () => { if (document.documentElement.hasAttribute('data-glass')) paper(); });
