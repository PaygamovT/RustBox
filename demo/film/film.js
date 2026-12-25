// The film: what happens when. The picture is a function of the time that clock.js hands out; the
// phone shows the real panel, and the finger's events go to it as they would on a phone. Sounds are
// not played here: `__film.sounds` tells tools/film-sound.py when they are due.
import { SONGS, config, connect, cover, music, pc, position, redraw, renew, say, second, setLang, sound, state } from '../pc.js';

const film = window.__film;
const lang = new URLSearchParams(location.search).get('lang') === 'ru' ? 'ru' : 'en';
setLang(lang);
document.documentElement.lang = lang;
const $ = (sel) => document.querySelector(sel);

// ---- helpers

const clamp = (v, low = 0, high = 1) => Math.min(high, Math.max(low, v));
const both = (t) => (t < 0.5 ? 4 * t ** 3 : 1 - (-2 * t + 2) ** 3 / 2); // slow at both ends
const out = (t) => 1 - (1 - t) ** 4; // arrives slowly
/** How far a move that starts at `start` and takes `d` seconds is. */
const part = (t, start, d, ease = both) => ease(clamp((t - start) / d));
/** Keyframes `[start, seconds, value]`: each move begins where the one before ended. */
function follow(keys, t, ease = both) {
  let v = keys[0][2];
  for (const [start, d, to] of keys.slice(1)) {
    if (t < start) break;
    const k = d ? part(t, start, d, ease) : 1;
    v = typeof to === 'number' ? v + (to - v) * k : to.map((x, i) => v[i] + (x - v[i]) * k);
  }
  return v;
}

// ---- the camera: what is in the middle, and how near (as a power of two)

const near = (x, y, zoom) => [x, y, Math.log2(zoom)];
const WIDE = near(960, 502, 1);
const PHONE = near(1517, 676, 2.16);
const LIMITS = near(1517, 640, 3.5);
const EDITOR = near(705, 397, 1.6);
const CAMERA = [
  [0, 0, PHONE],
  [3.0, 1.0, WIDE],
  [6.5, 0.9, PHONE],
  [10.2, 0.8, WIDE],
  [14.0, 0.8, PHONE],
  [18.6, 0.8, LIMITS],
  [21.7, 0.7, PHONE],
  [27.0, 0.9, EDITOR],
  [31.3, 0.8, WIDE],
];

// ---- words

const TITLES = [ // from, to, English, Russian; *the word that matters*
  [-1, 2.75, 'An old phone in a *drawer?*', 'Старый телефон лежит *без дела?*'],
  [3.7, 6.35, 'Now it controls *your computer*', 'Теперь он управляет *компьютером*'],
  [7.1, 10.1, 'Touch it, *the PC listens*', 'Касание, и *ПК слушается*'],
  [10.9, 13.0, 'Sound, screens, *music*', 'Звук, экраны, *музыка*'],
  [14.8, 18.5, 'See what *slows it down*', 'Видно, что *его тормозит*'],
  [19.2, 21.6, 'Your AI limits *in sight*', 'Лимиты Claude и Codex *на виду*'],
  [22.2, 26.8, 'More than *170 widgets*', 'Больше *170 виджетов*'],
  [27.8, 31.1, 'Arrange them *in your browser*', 'Раскладка *прямо в браузере*', 30],
  [32.0, 34.6, 'The phone *follows at once*', 'Телефон *сразу меняется*'],
];
const CLAIM = say('Free and open source. No cloud, no account.', 'Бесплатно, открытый код. Без облака и аккаунтов.');
const END = 35.5;
const LENGTH = 40.2;

$('#claim').textContent = CLAIM;
const titles = TITLES.map(([from, to, en, ru, top = 58]) => {
  const line = document.createElement('div');
  line.className = 'title';
  line.style.top = `${top}px`;
  let strong = false;
  const words = say(en, ru).split(' ').map((w) => {
    if (w.startsWith('*')) strong = true;
    const e = document.createElement(strong ? 'em' : 'span');
    e.textContent = w.replaceAll('*', '');
    e.style.display = 'inline-block';
    if (w.endsWith('*')) strong = false;
    return e;
  });
  words.forEach((e, i) => line.append(...(i ? [' ', e] : [e])));
  $('#titles').append(line);
  return { from, to, line, words };
});
function drawTitles(t) {
  for (const { from, to, line, words } of titles) {
    const gone = part(t, to, 0.2);
    line.hidden = t < from || gone >= 1;
    if (line.hidden) continue;
    words.forEach((e, i) => {
      const k = Math.min(part(t, from + i * 0.07, 0.18, out), 1 - gone);
      e.style.opacity = k;
      e.style.filter = k < 1 ? `blur(${7 * (1 - k)}px)` : '';
    });
  }
}

// ---- the finger: places are shares of the panel

const AT = { next: [0.904, 0.237], volume: [0.721, 0.511], loud: [0.7665, 0.511], light: [0.901, 0.746], dim: [0.846, 0.746], cpu: [0.42, 0.45], cross: [0.934, 0.082], pet: [0.17, 0.66] };
const right = [0.61, 0.43], left = [0.2, 0.46]; // from a place without a slider
const GESTURES = [ // start, seconds, from, to
  [1.75, 0.12, [0.5, 0.52], null, 'wake'],
  [7.75, 0.12, AT.next],
  [8.85, 0.95, AT.volume, AT.loud],
  [11.3, 0.55, AT.light, AT.dim],
  [12.35, 0.55, AT.dim, AT.light],
  [15.2, 0.12, AT.cpu],
  [18.25, 0.12, AT.cross],
  [22.75, 0.3, right, left],
  [23.75, 0.3, right, left],
  [24.75, 0.3, right, left],
  [25.7, 0.3, right, left],
  [34.7, 0.12, AT.pet],
];
const REST = [1.12, 1.35];
const PANEL = { x: 14, y: 13.5, w: 650, h: 292.6 };
/** Where the finger is, and how hard it presses. */
function finger(t) {
  let at = REST, press = 0, seen = 0;
  for (const [start, d, from, to] of GESTURES) {
    if (t < start - 0.5) break;
    const target = to ? follow([[0, 0, from], [start, d, to]], t, (k) => k * k * (3 - 2 * k)) : from;
    const come = part(t, start - 0.5, 0.45, out), go = part(t, start + d + 0.12, 0.45);
    const way = t < start + d + 0.12 ? come : 1 - go;
    const k = Math.max(0, way);
    at = [REST[0] + (target[0] - REST[0]) * k, REST[1] + (target[1] - REST[1]) * k];
    press = Math.min(part(t, start - 0.07, 0.07), 1 - part(t, start + d, 0.12));
    seen = clamp(k * 1.6);
  }
  return { at, press, seen };
}
let touching = null;
function touch(t) {
  const canvas = $('#panel').contentDocument.querySelector('canvas');
  const box = canvas.getBoundingClientRect();
  const fire = (type, [x, y]) => canvas.dispatchEvent(new (canvas.ownerDocument.defaultView.MouseEvent)(type, { clientX: box.width * x, clientY: box.height * y, button: 0, bubbles: true }));
  for (const g of GESTURES) {
    const [start, d, from, , what] = g;
    if (what) continue;
    if (!g.done && t >= start && touching !== g) { touching = g; fire('mousemove', from); fire('mousedown', from); }
    if (touching !== g) continue;
    const { at } = finger(Math.min(t, start + d));
    fire('mousemove', at);
    if (t >= start + d) { fire('mouseup', at); touching = null; g.done = true; }
  }
}

// ---- the computer

const COLOURS = ['#7aa2f7', '#bb9af7', '#9ece6a', '#e0af68', '#7dcfff', '#565f89'];
for (let i = 0; i < 15; i++) {
  const p = document.createElement('p');
  p.style.paddingLeft = `${[0, 24, 48, 48, 24, 0, 0, 24, 48, 72, 48, 24, 0, 24, 24][i]}px`;
  for (let k = 0; k < 2 + ((i * 7) % 3); k++) {
    const b = document.createElement('b');
    b.style.width = `${38 + ((i * 53 + k * 71) % 92)}px`;
    b.style.background = COLOURS[(i * 3 + k * 2) % COLOURS.length];
    p.append(b);
  }
  $('#lines').append(p);
}
const BUSY = [[0, 0, 0], [13.0, 1.2, 72], [17.9, 1.2, 0]];
const BUILD = [[0, 0, 0], [13.0, 5.0, 1]];
let shown = '';
function drawComputer(t) {
  const [title, artist, seconds] = SONGS[music.song];
  if (shown !== title) {
    shown = title;
    $('#art').src = `data:image/jpeg;base64,${cover().jpeg}`;
    $('#song').textContent = title;
    $('#artist').textContent = artist;
  }
  $('#played i').style.width = `${position() / seconds / 10}%`;
  $('#level').textContent = `${Math.round(sound.volume)}`;
  $('#osd .fill').style.width = `${sound.volume}%`;
  $('#osd').style.opacity = Math.min(part(t, 9.0, 0.2), 1 - part(t, 11.2, 0.4));
  $('#dark').style.opacity = clamp((65 - sound.screens[0].level) / 65) * 0.86;
  const built = follow(BUILD, t, (k) => k);
  $('#build').hidden = t < 13;
  $('#buildtext').textContent = built < 1 ? say(`Building… ${Math.round(built * 100)}%`, `Сборка… ${Math.round(built * 100)}%`) : say('Done', 'Готово');
  $('#build .fill').style.width = `${built * 100}%`;
}

// ---- the editor in the browser: the real one, with film/agent.js instead of the agent

const SCALE = 0.6025, BAR = 26;
const OPEN = 27.25, PICK = 29.0, SAVE = 30.35;
let defs = [], saved = null;
/** What the agent would answer. */
film.agent = (method, path, body) => {
  if (method === 'PUT' && path === '/api/config') {
    saved = { ...body, config_rev: body.config_rev + 1 };
    pc.hidden = [];
    redraw();
    return saved;
  }
  return {
    '/api/info': { protocol: 2, version: '0.2.0', os: 'windows', pc: 'DEMO-PC', config_rev: 1, usb_port: 8767, lan_port: 8766 },
    '/api/config': { ...(saved ?? config()), theme: { ...config().theme, lang }, lan: { enabled: true }, ping_host: '1.1.1.1' },
    '/api/widgets': defs, '/api/templates': [], '/api/feeds': [], '/api/secrets': { keys: [] },
    '/api/phones': { phones: [{ screen: [873, 393], lang }] },
  }[path];
};
const inEditor = (sel) => $('#editor').contentDocument.querySelector(sel);
/** Where something in the editor is on the screen of the computer. */
function place(e) {
  const r = e.getBoundingClientRect();
  return [(r.left + Math.min(r.width * 0.45, 70)) * SCALE, BAR + (r.top + r.height * 0.55) * SCALE];
}
async function openEditor() {
  defs = await (await fetch('/widgets.json')).json();
  $('#editor').src = '/editor.html';
  while (!film.stream || !inEditor('#panel')) await new Promise((r) => { setTimeout(r, 50); });
  film.stream('stats', state());
  renew();
  [...$('#editor').contentDocument.querySelectorAll('#pages li')].at(-1).querySelector('.title').click();
  const search = inEditor('#pal-search');
  search.value = say('Pet', 'Питомец');
  search.dispatchEvent(new Event('input'));
}
const done = new Set();
const once = (name, due, act) => { if (due && !done.has(name)) { done.add(name); act(); } };
let mouse = null;
function drawEditor(t) {
  const open = part(t, OPEN, 0.28, out);
  $('#browser').hidden = open <= 0;
  $('#browser').style.opacity = open;
  $('#browser').style.transform = open < 1 ? `scale(${0.93 + 0.07 * open})` : '';
  $('#mouse').style.opacity = part(t, 28.0, 0.2);
  if (t < 27.9) return;
  // both places are looked up once: nothing moves in the editor before the first click
  mouse ??= { pick: place(inEditor('#palette [data-type="pet"]')), save: place(inEditor('#btn-save')) };
  const [x, y] = follow([[0, 0, [760, 500]], [28.05, 0.8, mouse.pick], [29.45, 0.75, mouse.save], [30.7, 0.7, [800, 330]]], t);
  const click = Math.max(...[PICK, SAVE].map((c) => Math.min(part(t, c - 0.08, 0.08), 1 - part(t, c, 0.14))));
  $('#mouse').style.transform = `translate(${x}px, ${y}px) scale(${1 - 0.18 * click})`;
  once('pick', t >= PICK, () => inEditor('#palette [data-type="pet"]').click());
  once('save', t >= SAVE, () => inEditor('#btn-save').click());
}

// ---- one picture

const world = $('#world');
function draw(t) {
  const [x, y, power] = follow(CAMERA, t);
  const zoom = 2 ** power;
  world.style.transform = `translate(${960 - x * zoom}px, ${540 - y * zoom}px) scale(${zoom})`;
  $('#off').style.opacity = 1 - part(t, 1.9, 0.45);
  const f = finger(t);
  const dot = $('#finger');
  dot.style.opacity = f.seen;
  dot.style.transform = `translate(${PANEL.x + f.at[0] * PANEL.w}px, ${PANEL.y + f.at[1] * PANEL.h}px) scale(${(1 - 0.24 * f.press) * (zoom > 2.5 ? 0.75 : 1)})`;
  drawTitles(t);
  drawComputer(t);
  drawEditor(t);
  // the last touch opens the end card
  const open = part(t, END, 0.55, both);
  const end = $('#end');
  end.hidden = open <= 0;
  if (!end.hidden) {
    const cx = 960 + (1178 + PANEL.x + AT.pet[0] * PANEL.w - x) * zoom, cy = 540 + (556 + PANEL.y + AT.pet[1] * PANEL.h - y) * zoom;
    end.style.clipPath = open < 1 ? `circle(${open * 2100}px at ${cx}px ${cy}px)` : '';
    const pop = (e, start, d, move) => { const k = part(t, END + start, d, out); e.style.opacity = clamp(k * 1.5); e.style.transform = move(1 - k); };
    pop($('#end img'), 0.35, 0.6, (k) => `scale(${1 - 0.45 * k}) rotate(${-14 * k}deg)`);
    pop($('#end h1'), 0.6, 0.55, (k) => `translateY(${30 * k}px)`);
    pop($('#end p'), 0.95, 0.5, () => '');
    pop($('#end code'), 1.35, 0.5, (k) => `scale(${1 - 0.12 * k})`);
  }
}

// ---- run: `__film.frame(t)` is called after every step of the clock

film.length = LENGTH;
film.sounds = {
  length: LENGTH, wake: 1.9, end: END, volume: [], next: 7.75,
  taps: GESTURES.filter((g) => !g[3]).map((g) => g[0]), slides: GESTURES.filter((g) => g[3]).map((g) => [g[0], g[1]]),
  moves: CAMERA.slice(1).map(([start, d]) => [start, d]), clicks: [PICK, SAVE],
};
film.frame = (t) => {
  touch(t);
  pc.busy = follow(BUSY, t);
  film.sounds.volume.push([t, sound.volume, music.song]);
  draw(t);
};

async function start() {
  const frame = $('#panel');
  while (!frame.contentWindow?.panel) await new Promise((r) => { frame.addEventListener('load', r, { once: true }); });
  const inside = frame.contentWindow;
  // sharp at the nearest shot, and a little more than enough in the others
  Object.defineProperty(inside, 'panelDensity', { get: () => 3.2, set() {} });
  await inside.panel.ready;
  [pc.calm, pc.hidden] = [true, ['pet']];
  connect(inside.panel, { state: (s) => film.stream?.('stats', s), feed: (f) => film.stream?.('feed', f) });
  setInterval(second, 1000);
  await openEditor();
  film.ready = true;
}
draw(0);
start();
