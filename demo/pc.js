// The computer behind the demo (demo.js) and the film (film/): an invented PC, home and working day.
// The panel tells which data its widgets need (`missing`, `ask`) and what a finger did (`action`);
// this file answers both. The messages are described in crates/phone/src/core/manager_web.rs.

const HOUR = 3600e3;
const GB = 2 ** 30;
const clamp = (v, low, high) => Math.min(high, Math.max(low, v));
const round1 = (v) => Math.round(v * 10) / 10;

let lang = 'en';
export const setLang = (l) => { lang = l; };
/** The invented names exist in two languages; the panel's own words in all of them. */
export const say = (en, russian) => (lang === 'ru' ? russian : en);

// ---- pages of the panel

const w = (type, x, y, width, height, options = {}) => ({ type, x, y, w: width, h: height, options });
const PLACE = 'Lisbon';
export const pages = () => [
  { id: 'desk', title: say('Desk', 'Стол'), widgets: [
    w('clock', 0, 0, 4, 2), w('codex-quota', 4, 0, 2, 2), w('codexbar', 6, 0, 2, 2, { providers: ['claude'] }), w('media', 8, 0, 4, 2),
    w('weather', 0, 2, 4, 2, { location: PLACE }), w('stat', 4, 2, 2, 2, { metric: 'cpu' }), w('stat', 6, 2, 2, 2, { metric: 'ram' }),
    w('audio-mixer', 8, 2, 2, 2), w('audio-outputs', 10, 2, 2, 2),
    w('pomodoro', 0, 4, 2, 2, { sound: false }), w('timer', 2, 4, 2, 2, { label: say('Tea', 'Чай'), sound: false }),
    w('stat', 4, 4, 2, 2, { metric: 'gpu' }), w('stat', 6, 4, 2, 2, { metric: 'net' }), w('audio-inputs', 8, 4, 2, 2), w('brightness', 10, 4, 2, 2),
  ] },
  { id: 'work', title: say('Work', 'Работа'), widgets: [
    w('tasks', 0, 0, 5, 4), w('tasknote', 0, 4, 5, 2), w('sessions', 5, 0, 4, 4), w('calendar', 9, 0, 3, 4),
    w('worldclock', 5, 4, 7, 2, { zones: [`${say('Lisbon', 'Лиссабон')}=Europe/Lisbon`, `${say('New York', 'Нью-Йорк')}=America/New_York`, `${say('Tokyo', 'Токио')}=Asia/Tokyo`, `${say('Sydney', 'Сидней')}=Australia/Sydney`] }),
  ] },
  { id: 'system', title: say('System', 'Система'), widgets: [
    w('gauge', 0, 0, 3, 3, { metric: 'cpu' }), w('gauge', 3, 0, 3, 3, { metric: 'ram' }), w('gauge', 6, 0, 3, 3, { metric: 'gputemp' }),
    w('topprocs', 9, 0, 3, 3), w('chart', 0, 3, 8, 3, { metrics: ['cpu', 'ram', 'gpu'] }), w('meters', 8, 3, 4, 3),
  ] },
  { id: 'deck', title: say('Deck', 'Кнопки'), widgets: [
    w('shortcuts', 0, 0, 12, 6, { columns: 5, items: [
      ['Browser', 'Браузер', '🌐'], ['Editor', 'Редактор', '💻'], ['Terminal', 'Терминал', '⌨️'], ['Files', 'Файлы', '📁'], ['Music', 'Музыка', '🎵'],
      ['Screenshot', 'Снимок', '📷'], ['Mute mic', 'Микрофон', '🎙'], ['Record', 'Запись', '🔴'], ['Lights', 'Свет', '💡'], ['Lock PC', 'Блокировка', '🔒'],
    ].map(([en, r, icon]) => `${say(en, r)} | keys:f13 | ${icon}`) }),
  ] },
  { id: 'home', title: say('Home', 'Дом'), widgets: [
    w('ha', 0, 0, 6, 3, { title: say('Rooms', 'Комнаты'), items: 'light.desk\nlight.kitchen\nswitch.fan\nsensor.bedroom\nlock.door\ncover.blinds' }),
    w('forecast', 6, 0, 6, 3, { location: PLACE, mode: 'daily' }), w('pet', 0, 3, 3, 3), w('sun', 3, 3, 3, 3, { location: PLACE }),
    w('air', 6, 3, 3, 3, { location: PLACE }), w('moon', 9, 3, 3, 3),
  ] },
];
let accent = '#4da3ff';
export const setAccent = (colour) => { accent = colour; };
export const config = () => ({
  config_rev: 1,
  grid: { cols: 12, rows: 6 },
  theme: { bg: '#0b0d12', fg: '#e8ecf4', accent, tint: '#8b5cf6', radius: 12, gap: 6, glass: true, lang: 'auto', font: 'system' },
  display: { idle_return_sec: 0 },
  pages: pages().map((p) => ({ ...p, enabled: true, idle_sec: 0, widgets: p.widgets.map((x, i) => ({ id: `${p.id}${i}`, ...x })).filter((x) => !pc.hidden.includes(x.type)) })),
});

// ---- the invented computer

/** A value that wanders between two limits. */
const wander = (value, low, high, step) => () => (value = clamp(value + (Math.random() - 0.5) * step, low, high));
const base = wander(14, 7, 30, 7), ram = wander(47, 44, 52, 0.7), gpu = wander(16, 4, 46, 9), warm = wander(52, 47, 63, 1.6);
let burst = 0;
const last = (list, v, n = 90) => { list.push(v); if (list.length > n) list.shift(); return list; };
/** For the film: `calm` = no load by chance, `busy` = how much the compiler takes now, `hidden` = types
 *  of widgets that are not on the pages yet. */
export const pc = { ev: 0, calm: false, busy: 0, hidden: [], cpu: 14, ram: 47, gpu: 16, warm: 52, down: 2e5, cores: [], hist: { gpu: [], vram: [], gputemp: [], swap: [] } };

export function tick() {
  if (!pc.calm && Math.random() < 0.035) burst = 4 + Math.random() * 6;
  burst = Math.max(0, burst - 1);
  pc.cpu = clamp(base() + pc.busy + (burst ? 26 + Math.random() * 18 : 0), 3, 97);
  pc.cores = Array.from({ length: 16 }, (_, i) => clamp(pc.cpu * (1.7 - i * 0.085) + (Math.random() - 0.5) * 16, 0, 100));
  pc.ram = ram();
  pc.gpu = gpu();
  pc.warm = warm();
  last(pc.hist.gpu, round1(pc.gpu)); last(pc.hist.vram, round1(31 + pc.gpu / 8)); last(pc.hist.gputemp, round1(pc.warm)); last(pc.hist.swap, 6.5);
  pc.down = Math.random() < 0.12 ? 6e6 * Math.random() : 4e4 + 3e5 * Math.random();
  pc.ev += 1;
}
export const state = () => ({
  ev: pc.ev, t: Date.now(),
  cpu: { total: pc.cpu, cores: pc.cores, freq_mhz: 3800, temp_c: 58 },
  ram: { used: Math.round(32 * GB * pc.ram / 100), total: 32 * GB, percent: pc.ram },
  disks: [['C:', 512, 61], ['D:', 2048, 38]].map(([name, size, percent]) => ({ name, mount: `${name}\\`, used: size * GB * percent / 100, total: size * GB, percent, read_bps: 0, write_bps: 0 })),
  net: { down_bps: pc.down, up_bps: pc.down / 9, ifaces: [{ name: 'Ethernet', down_bps: pc.down, up_bps: pc.down / 9 }] },
  ping: { host: '1.1.1.1', ms: 9 + Math.random() * 4 },
  uptime_s: 31000 + pc.ev,
});

const PROGRAMS = [ // name, processes, share of the load, megabytes
  ['Web browser', 'Браузер', 27, 0.3, 3150], ['Code editor', 'Редактор кода', 12, 0.2, 1730], ['Compiler', 'Компилятор', 6, 0.16, 940],
  ['Music player', 'Музыка', 5, 0.05, 412], ['Video call', 'Видеозвонок', 4, 0.09, 688], ['Chat', 'Чат', 7, 0.03, 566], ['Terminal', 'Терминал', 3, 0.02, 148],
  ['Desktop', 'Рабочий стол', 1, 0.04, 236], ['Backup', 'Резервная копия', 1, 0.05, 84], ['Virus scanner', 'Антивирус', 2, 0.03, 271], ['Mail', 'Почта', 2, 0.01, 193],
  ['Photo sync', 'Синхронизация фото', 1, 0.01, 122], ['RustBox', 'RustBox', 1, 0.002, 24],
];
const processes = () => ({
  total: 286, group_count: 97,
  groups: PROGRAMS.map(([en, russian, count, share, mem], i) => ({
    name: en.toLowerCase(), title: say(en, russian), count, locked: false,
    cpu: round1((pc.cpu - pc.busy) * share * (0.7 + Math.random() * 0.6) + (en === 'Compiler' ? pc.busy : 0)), mem_mb: mem * (0.98 + Math.random() * 0.04),
    inst: [{ pid: 1000 + i * 37, start: 1, cpu: round1(pc.cpu * share), mem_mb: mem / count }],
  })),
});

// ---- music: the songs do not exist

export const SONGS = [['Night Bus to the Sea', 'Paper Harbour', 214, 262, 330], ['Slow Orbit', 'Glass Orchard', 187, 190, 160], ['Tin Roof Rain', 'The Quiet Engines', 243, 24, 350]];
export const music = { song: 0, playing: true, at: 71e3, since: Date.now() };
export const position = () => music.at + (music.playing ? Date.now() - music.since : 0);
function jump(to) { music.at = clamp(to, 0, SONGS[music.song][2] * 1000); music.since = Date.now(); }
function song(step) { music.song = (music.song + step + SONGS.length) % SONGS.length; jump(0); }
const media = () => {
  const [title, artist, seconds] = SONGS[music.song];
  return { supported: true, active: true, app: 'Music', title, artist, album: '', key: title, status: music.playing ? 'playing' : 'paused', pos_ms: position(), dur_ms: seconds * 1000, can_next: true, can_prev: true, can_toggle: true };
};
/** A cover drawn on the spot. */
export function cover() {
  const [title, , , a, b] = SONGS[music.song];
  const c = document.createElement('canvas'); c.width = c.height = 240;
  const g = c.getContext('2d'), sky = g.createLinearGradient(0, 0, 240, 240);
  sky.addColorStop(0, `hsl(${a} 70% 34%)`); sky.addColorStop(1, `hsl(${b} 75% 58%)`);
  g.fillStyle = sky; g.fillRect(0, 0, 240, 240);
  g.fillStyle = '#ffffffd0'; g.beginPath(); g.arc(168, 78, 30, 0, 7); g.fill();
  for (let i = 0; i < 5; i++) {
    g.fillStyle = `hsl(${b} 60% ${26 - i * 4}% / .75)`; g.beginPath(); g.moveTo(0, 240);
    for (let x = 0; x <= 240; x += 8) g.lineTo(x, 140 + i * 20 + Math.sin(x / (30 + i * 9) + i * 2) * 13);
    g.lineTo(240, 240); g.fill();
  }
  return { key: title, jpeg: c.toDataURL('image/jpeg', 0.88).split(',')[1] };
}

// ---- sound and screens

export const sound = {
  volume: 42, muted: false,
  apps: [['Music player', 78], ['Web browser', 55], ['Video call', 90]].map(([app, volume]) => ({ app, volume, muted: false })),
  outputs: [['Speakers', 'Колонки'], ['Headphones', 'Наушники']], output: 0, inputs: [['Desk microphone', 'Микрофон'], ['Headset', 'Гарнитура']], input: 0,
  screens: [['main', ['Main screen', 'Главный'], 65], ['side', ['Side screen', 'Боковой'], 40]].map(([id, name, level]) => ({ id, name, level })),
};
const peak = (level, muted) => (muted || !music.playing ? 0 : Math.round(level * (0.35 + Math.random() * 0.4)));
const sessions = () => ({
  supported: true, master: { name: say(...sound.outputs[sound.output]), volume: sound.volume, muted: sound.muted, peak: peak(sound.volume, sound.muted) },
  sessions: sound.apps.map((a, i) => ({ ...a, peak: i ? 0 : peak(a.volume, a.muted) })),
});
const devices = () => {
  const list = (names, on, prefix) => names.map((name, i) => ({ id: `${prefix}${i}`, name: say(...name), media: i === on, console: i === on, comms: i === on, muted: false, peak: 0, volume: sound.volume, left: 100, right: 100 }));
  return { supported: true, panic: false, ptt: null, outputs: list(sound.outputs, sound.output, 'out'), inputs: list(sound.inputs, sound.input, 'in') };
};

// ---- weather: the place is real, the sky is not

const pad = (n) => String(n).padStart(2, '0');
const local = (t) => { const d = new Date(t); return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`; };
const warmth = (t) => { const h = new Date(t).getHours(); return 15 + 4.6 * Math.sin((h - 9) / 24 * 2 * Math.PI); };
const night = (t) => { const h = new Date(t).getHours(); return h < 7 || h > 18; };
function weather() {
  const now = Date.now(), start = now - now % HOUR, day = new Date(); day.setHours(0, 0, 0, 0);
  const hours = Array.from({ length: 26 }, (_, i) => start + i * HOUR), days = Array.from({ length: 7 }, (_, i) => +day + i * 24 * HOUR);
  const codes = [2, 1, 61, 3, 0, 1, 80];
  return {
    city: say('Lisbon', 'Лиссабон'), lat: 38.72, lon: -9.14, utc_offset_seconds: -new Date().getTimezoneOffset() * 60,
    current: { time: local(now), interval: 900, temperature_2m: warmth(now), apparent_temperature: warmth(now) - 1.4, weather_code: 2, is_day: night(now) ? 0 : 1, relative_humidity_2m: 64, pressure_msl: 1018.4, wind_speed_10m: 4.2, wind_direction_10m: 300, wind_gusts_10m: 8.1 },
    now: { visibility: 24000, dew_point: 9.1, uv: night(now) ? 0 : 3.4, pressure_trend: 0.6 },
    yesterday: { max: 18.2, min: 11.4, weather_code: 1 },
    hourly: { time: hours.map(local), temperature_2m: hours.map(warmth), weather_code: hours.map((_, i) => [2, 2, 1, 1, 0, 3][i % 6]), precipitation_probability: hours.map((_, i) => (i % 7) * 3), is_day: hours.map((t) => (night(t) ? 0 : 1)) },
    daily: { time: days.map((t) => local(t).slice(0, 10)), weather_code: codes, temperature_2m_max: [19.4, 20.1, 17.2, 17.8, 21.3, 22.0, 18.4], temperature_2m_min: [11.2, 12.0, 12.8, 10.9, 10.4, 12.6, 13.1],
      precipitation_probability_max: [8, 4, 78, 22, 0, 6, 61], sunrise: days.map((t) => local(t + 7.2 * HOUR)), sunset: days.map((t) => local(t + 18.6 * HOUR)), daylight_duration: days.map(() => 41000), uv_index_max: [4.1, 4.4, 2.2, 3.1, 4.9, 5.0, 2.8] },
  };
}

// ---- work and home

// names in both languages, or what somebody typed into the panel
const words = (t) => (Array.isArray(t) ? say(...t) : t);
const todo = {
  next: 20,
  note: { text: ['Demo at 15:00. Ask Mira about the logo.', 'Показ в 15:00. Спросить Миру про логотип.'], by: 'user', at_ms: Date.now() - 8 * 60e3 },
  tasks: [
    { id: 1, title: ['Prepare the demo', 'Подготовить показ'], done: false, daily: false, by: 'user', subs: [{ id: 2, title: ['Slides', 'Слайды'], done: true }, { id: 3, title: ['Charge the phone', 'Зарядить телефон'], done: false }] },
    { id: 4, title: ['Reply to Mira', 'Ответить Мире'], done: true, daily: false, by: 'user', subs: [] },
    { id: 5, title: ['Water the plants', 'Полить цветы'], done: false, daily: true, by: 'user', subs: [] },
    { id: 6, title: ['Check the test results', 'Проверить результаты тестов'], done: false, daily: false, by: 'claude', subs: [] },
  ],
};
const tasks = () => ({
  day: local(Date.now()).slice(0, 10), next: todo.next, note: { ...todo.note, text: words(todo.note.text) },
  tasks: todo.tasks.map((t) => ({ ...t, title: words(t.title), subs: t.subs.map((x) => ({ ...x, title: words(x.title) })) })),
});
function toggle({ id, sub }) {
  const task = todo.tasks.find((t) => t.id === id);
  const item = sub ? task?.subs.find((s) => s.id === sub) : task;
  if (item) item.done = !item.done;
}
const minutes = (n) => Date.now() - n * 60e3;
const coding = () => ({ sessions: [
  ['claude', 'website', say('Rewrite the login page', 'Переписать страницу входа'), 'working', 0], ['codex', 'api', say('Add export to CSV', 'Добавить выгрузку в CSV'), 'waiting', 2], ['claude', 'docs', say('Update the guide', 'Обновить руководство'), 'idle', 34],
].map(([agent, branch, title, how, ago], i) => ({ agent, id: `s${i}`, title, branch, state: how, updated: minutes(ago) })) });

const rooms = [
  ['light.desk', 'Desk lamp', 'Лампа', 'on', { brightness: 70 }], ['light.kitchen', 'Kitchen', 'Кухня', 'off'], ['switch.fan', 'Fan', 'Вентилятор', 'off'],
  ['sensor.bedroom', 'Bedroom', 'Спальня', '21.4', { unit: '°C', device_class: 'temperature' }], ['lock.door', 'Front door', 'Дверь', 'locked'], ['cover.blinds', 'Blinds', 'Шторы', 'open'],
].map(([id, en, russian, how, more]) => ({ id, en, russian, state: how, more }));
const OTHER = { on: 'off', off: 'on', locked: 'unlocked', unlocked: 'locked', open: 'closed', closed: 'open' };
const home = () => ({ entities: rooms.map((r) => ({ id: r.id, label: say(r.en, r.russian), name: r.en, domain: r.id.split('.')[0], state: r.state, ...r.more })) });

const started = Date.now();
const card = (id, name, plan, hours, week, ends) => ({
  id, name, plan, extra: null, error: null, updated_at: Date.now(),
  limits: [['5-hour', hours, 18000, ends], ['Weekly', week, 604800, 62]].map(([label, percent, window_s, h]) => ({ label, percent, window_s, desc: null, resets_at: started + h * HOUR, severity: percent >= 95 ? 'critical' : percent >= 80 ? 'warning' : 'normal' })),
});
const limits = (id) => {
  const cards = [card('claude', 'Claude', 'Pro', 38, 22, 2.7), card('codex', 'Codex', 'Plus', 12, 64, 3.9)];
  return { codex_session: null, providers: cards.filter((c) => id.includes(c.id)) };
};

// ---- what the widgets get: by the first word of the feed's name; [data, seconds between changes]

const FEEDS = {
  'sys-x': [() => ({ cpu: { name: 'AMD Ryzen 7 7700 8-Core Processor', temp: 58, power: 41 }, swap: { used: 1.3 * GB, total: 20 * GB }, hist: pc.hist,
    gpus: [{ name: 'NVIDIA GeForce RTX 4060', vendor: 'nvidia', integrated: false, util: pc.gpu, vram_used: 2.6 * GB, vram_total: 8 * GB, shared_used: 0.2 * GB, shared_total: 16 * GB, temp: pc.warm, power: 38 + pc.gpu, power_limit: 115, clock: 1920 }] }), 1],
  'sys-procs': [processes, 2],
  quotas: [limits, 60],
  media: [media, 10],
  'media-art': [cover],
  volume: [() => ({ supported: true, level: sound.volume, muted: sound.muted })],
  'audio-sessions': [sessions, 1],
  'audio-devices': [devices],
  'audio-brightness': [() => ({ supported: true, monitors: sound.screens.map((s) => ({ ...s, name: say(...s.name) })) })],
  weather: [weather, 600],
  air: [() => ({ city: say('Lisbon', 'Лиссабон'), aqi: 31, pm2_5: 7.4, pm10: 15.1, no2: 12.8, ozone: 61.5 })],
  tasks: [tasks],
  'ai-sessions': [coding, 20],
  ha: [home],
  attention: [() => ({ seq: 0, prompts: [], notices: [] })],
};

let panel = null;
let hooks = {};
const wanted = new Map(); // id -> { rev, due }
export const send = (message) => panel?.send(message);
function feed(id) {
  const [make, every] = FEEDS[id.split(':')[0]] ?? [];
  if (!make) return;
  const entry = wanted.get(id) ?? { rev: 0 };
  entry.rev += 1;
  entry.due = every ? Date.now() + every * 1000 - 50 : Infinity;
  if (id !== 'sys-procs' || entry.rev === 1) wanted.set(id, entry);
  const event = { id, rev: entry.rev, t: Date.now(), ok: true, error: null, data: make(id) };
  send({ type: 'feed', feed: event });
  hooks.feed?.(event);
}
/** Something changed: send the feeds that show it. */
const refresh = (...names) => { for (const id of wanted.keys()) if (names.includes(id.split(':')[0])) feed(id); };

// ---- what a finger does

const app = (name) => sound.apps.find((a) => a.app === name) ?? {};
const ACTIONS = {
  'media.control': ({ op }) => { if (op === 'play_pause') { jump(position()); music.playing = !music.playing; } else song(op === 'next' ? 1 : -1); refresh('media', 'media-art'); },
  'dmedia.seek': ({ pos_ms, delta_ms }) => { jump(pos_ms ?? position() + delta_ms); refresh('media'); },
  'audio.volume': ({ level }) => { sound.volume = level; sound.muted = false; refresh('audio-sessions', 'volume'); },
  'audio.mute': () => { sound.muted = !sound.muted; refresh('audio-sessions', 'volume'); },
  'audio.app.volume': ({ app: name, level }) => { app(name).volume = level; refresh('audio-sessions'); },
  'audio.app.mute': ({ app: name }) => { app(name).muted = !app(name).muted; refresh('audio-sessions'); },
  'audio.default': ({ device }) => { sound[device.startsWith('out') ? 'output' : 'input'] = +device.at(-1); refresh('audio-devices', 'audio-sessions'); },
  'brightness.set': ({ monitor, level }) => { sound.screens.find((x) => x.id === monitor).level = level; refresh('audio-brightness'); },
  'tasks.toggle': (args) => { toggle(args); refresh('tasks'); },
  'tasks.add': ({ title, subtasks }) => { todo.tasks.push({ id: todo.next++, title, done: false, daily: false, by: 'user', subs: (subtasks ?? []).map((t) => ({ id: todo.next++, title: t, done: false })) }); refresh('tasks'); },
  'tasks.delete': ({ id, sub }) => { const t = todo.tasks.find((x) => x.id === id); if (sub) t.subs = t.subs.filter((s) => s.id !== sub); else todo.tasks = todo.tasks.filter((x) => x !== t); refresh('tasks'); },
  'tasks.edit': ({ id, sub, title }) => { const t = todo.tasks.find((x) => x.id === id); (sub ? t.subs.find((s) => s.id === sub) : t).title = title; refresh('tasks'); },
  'tasks.note': ({ text }) => { todo.note = { text, by: 'user', at_ms: Date.now() }; refresh('tasks'); },
  'ha.call': ({ entity_id }) => { const r = rooms.find((x) => x.id === entity_id); r.state = OTHER[r.state] ?? r.state; refresh('ha'); },
};
/** Do what the panel would ask the PC for. */
export function act(name, args = {}) {
  ACTIONS[name]?.(args);
  hooks.log?.(name, args);
}
function receive(m) {
  if (m.type === 'missing') m.feeds.forEach(feed);
  if (m.type === 'ask') feed(m.feed);
  if (m.type === 'action') act(m.action.action, m.action.args);
  if (m.type === 'page') hooks.page?.(m.page);
}

/** Send every feed again, for example in another language. */
export const renew = () => { for (const id of wanted.keys()) feed(id); };
export const look = () => send({ type: 'look', width: 873, lang, edit: false });
export const redraw = () => send({ type: 'config', config: config() });

/** One second passes. */
export function second() {
  if (music.playing && position() >= SONGS[music.song][2] * 1000) act('media.control', { op: 'next' });
  tick();
  const now = state();
  send({ type: 'state', state: now });
  hooks.state?.(now);
  for (const [id, entry] of wanted) if (Date.now() >= entry.due) feed(id);
}

/** Connect the panel. `log(name, args)` hears what the phone asks for, `page(id)` which page it shows,
 *  `state` and `feed` what it is sent. */
export function connect(p, h) {
  [panel, hooks] = [p, h];
  panel.onmessage = receive;
  look();
  send({ type: 'link', pc: 'DEMO-PC', wifi: true });
  redraw();
}
