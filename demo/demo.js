// The page around the panel: its words and the controls under the phone. The data is in pc.js.
import { act, connect, pages, redraw, renew, look, second, send, setAccent, setLang, state, tick } from './pc.js';

const $ = (sel) => document.querySelector(sel);

// ---- words of this page

const RU = {
  tagline: 'Старый Android-телефон как живая панель управления компьютером',
  broken: 'Этот браузер не может показать демо: нужны WebGL и WebAssembly.',
  try: 'Попробуйте', weather: 'Открыть погоду', cpu: 'Что грузит процессор?', next: 'Следующая страница', track: 'Следующий трек',
  look: 'Вид', film: 'Ролик, 40 с', sent: 'Телефон → ПК', nothing: 'пока ничего: нажмите что-нибудь на телефоне', foot: 'Открытый код, написано на Rust.',
  note: 'Это сама программа с телефона, собранная для браузера: нажимайте, тяните и листайте, как на телефоне. Компьютер за ней выдуман, настоящих данных здесь нет. На вашем столе цифры приходят с вашего ПК по Wi-Fi или USB, без облака.',
};
const LANGUAGES = { en: 'English', de: 'Deutsch', es: 'Español', fr: 'Français', it: 'Italiano', ja: '日本語', ko: '한국어', nl: 'Nederlands', pl: 'Polski', pt: 'Português', ru: 'Русский', tr: 'Türkçe', uk: 'Українська', zh: '中文' };
let lang = Object.keys(LANGUAGES).find((l) => navigator.language?.toLowerCase().startsWith(l)) ?? 'en';
const ru = () => lang === 'ru';
const english = Object.fromEntries([...document.querySelectorAll('[data-t]')].map((e) => [e.dataset.t, e.textContent]));
function translate() {
  document.documentElement.lang = ru() ? 'ru' : 'en';
  for (const e of document.querySelectorAll('[data-t]')) e.textContent = (ru() && RU[e.dataset.t]) || english[e.dataset.t];
}

// ---- the controls under the phone

let page = 'desk';
const pause = (ms) => new Promise((r) => { setTimeout(r, ms); });
/** Tap the panel; the place is in shares of its size. */
async function tap(x, y) {
  const canvas = $('#panel').contentDocument.querySelector('canvas'), box = canvas.getBoundingClientRect();
  const at = { clientX: box.width * x, clientY: box.height * y, button: 0, bubbles: true };
  for (const type of ['mousemove', 'mousedown', 'mouseup']) { canvas.dispatchEvent(new MouseEvent(type, at)); await pause(70); }
}
async function show(id) {
  if (page === id) return;
  send({ type: 'page', page: id });
  await pause(500);
}
const DO = {
  weather: async () => { await show('desk'); await tap(0.19, 0.44); },
  cpu: async () => { await show('desk'); await tap(0.42, 0.42); },
  next: () => { const ids = pages().map((p) => p.id); send({ type: 'page', page: ids[(ids.indexOf(page) + 1) % ids.length] }); },
  track: () => act('media.control', { op: 'next' }),
};
for (const b of document.querySelectorAll('[data-do]')) b.onclick = () => DO[b.dataset.do]();

$('#lang').append(...Object.entries(LANGUAGES).map(([id, name]) => new Option(name, id, false, id === lang)));
$('#lang').onchange = (e) => { lang = e.target.value; setLang(lang); translate(); look(); redraw(); renew(); };
const colours = ['#4da3ff', '#8b5cf6', '#2fd3b5', '#f5a623', '#ff5c7a'];
$('#colours').append(...colours.map((c) => {
  const b = document.createElement('button');
  b.className = 'dot'; b.style.setProperty('--c', c); b.ariaLabel = c; b.ariaPressed = String(c === colours[0]);
  b.onclick = () => { setAccent(c); for (const x of $('#colours').children) x.ariaPressed = String(x === b); redraw(); };
  return b;
}));

/** What the phone asked the PC for. */
function log(name, args) {
  const line = document.createElement('b');
  line.textContent = name;
  delete $('#log').dataset.t; // no longer the text about nothing
  $('#log').replaceChildren(line, ` ${JSON.stringify(args ?? {})}`);
}

// ---- start

async function start() {
  const frame = $('#panel');
  if (frame.contentDocument?.readyState !== 'complete' || !frame.contentWindow.panel) await new Promise((r) => { frame.onload = r; });
  const { panel } = frame.contentWindow;
  await panel.ready;
  setLang(lang);
  connect(panel, { log, page: (id) => { page = id; } });
  for (let i = 0; i < 60; i++) { tick(); send({ type: 'state', state: state() }); await pause(20); } // the last minute, played fast
  setInterval(second, 1000);
}
translate();
start().catch((e) => { console.warn(e); $('.desk').hidden = true; $('#broken').hidden = false; });
