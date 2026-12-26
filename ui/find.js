/* Поиск по списку, общий для обзора и быстрого перехода. */
const LAT = "qwertyuiop[]asdfghjkl;'zxcvbnm,.", CYR = 'йцукенгшщзхъфывапролджэячсмитьбю', UKR = 'йцукенгшщзхїфівапролджєячсмитьбю';
/* То же слово, набранное в другой раскладке: «vjnnj» и «мотто». */
const flips = q => [[LAT, CYR], [LAT, UKR], [CYR, LAT], [UKR, LAT]].map(([from, to]) => [...q].map(c => { const i = from.indexOf(c); return i < 0 ? c : to[i]; }).join(''));
const fits = (query, texts) => {
  const q = query.trim().toLowerCase(), low = texts.map(t => (t ?? '').toLowerCase());
  // Каждое слово запроса должно где-то найтись.
  return [q, ...flips(q)].some(v => v.split(/\s+/).every(w => low.some(t => t.includes(w))));
};
const MARKS = { work: 'Рабочий', test: 'Тестовый' };
