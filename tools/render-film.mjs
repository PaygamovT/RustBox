// Renders the film of demo/film picture by picture, in a Chrome without a window. Nothing on the PC
// changes and none of its data is used: the computer in the film is invented (demo/pc.js).
//   node tools/render-film.mjs en target/film/en.mp4 [--fps 30] [--from 0 --to 12]
//   node tools/render-film.mjs ru target/film --stills 0,2.5,9     (pictures to look at)
// Needs tools/build-panel first, Chrome (CHROME=path), ffmpeg for a film, and an agent that runs on
// this PC: only for its list of widget types (or --widgets file.json with the same list).
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, extname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gunzipSync } from 'node:zlib';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const [lang = 'en', target = 'target/film/en.mp4', ...rest] = process.argv.slice(2);
const option = (name, or) => { const i = rest.indexOf(`--${name}`); return i < 0 ? or : rest[i + 1]; };
const fps = +option('fps', 30), stills = option('stills', '').split(',').filter(Boolean).map(Number);
const sleep = (ms) => new Promise((r) => { setTimeout(r, ms); });

// ---- the files, from where they are in the project

const assets = join(root, 'crates/editor/assets');
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.json': 'application/json', '.wasm': 'application/wasm' };
function file(path) {
  if (path === '/panel/panel.wasm' || path === '/editor/panel/panel.wasm') return gunzipSync(readFileSync(join(assets, 'panel/panel.wasm.gz')));
  if (path === '/editor/widgets/index.json') return JSON.stringify(readdirSync(join(assets, 'widgets')).filter((f) => f.endsWith('.js')).map((f) => `/editor/widgets/${f}`));
  if (path === '/editor/locales/index.json') return JSON.stringify(['en', 'ru'].map((code) => ({ code, name: code, rtl: false })));
  if (path === '/editor/catalogue_ru.json') return readFileSync(join(root, 'crates/protocol/catalogue_ru.json'));
  if (path === '/widgets.json') return widgets;
  if (path === '/editor.html') return readFileSync(join(assets, 'index.html'), 'utf8').replace('<head>', '<head><script src="/film/agent.js"></script>');
  const places = [['/panel/', join(assets, 'panel')], ['/editor/locales/', join(root, 'crates/protocol/locales')], ['/editor/', assets], ['/film/', join(root, 'demo/film')], ['/icon.svg', join(root, 'assets/icon.svg')], ['/', join(root, 'demo')]];
  const [prefix, folder] = places.find(([p]) => path.startsWith(p));
  const name = join(folder, path.slice(prefix.length) || (prefix === '/icon.svg' ? '' : 'index.html'));
  return name.startsWith(root) && existsSync(name) ? readFileSync(name) : null;
}
const list = option('widgets', 'http://127.0.0.1:8765/api/widgets');
const widgets = list.startsWith('http') ? await (await fetch(list)).text() : readFileSync(list);
const server = createServer((req, res) => {
  const path = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  const body = file(path.endsWith('/') ? `${path}index.html` : path);
  const type = TYPES[extname(path)] ?? 'text/html';
  res.writeHead(body ? 200 : 404, { 'Content-Type': type.startsWith('text/') ? `${type}; charset=utf-8` : type }).end(body ?? '');
});
await new Promise((r) => { server.listen(0, '127.0.0.1', r); });

// ---- Chrome

const candidates = [process.env.CHROME, 'C:/Program Files/Google/Chrome/Application/chrome.exe', '/usr/bin/google-chrome', '/usr/bin/chromium', '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'];
const profile = mkdtempSync(join(tmpdir(), 'rustbox-film-'));
const port = 19000 + Math.floor(Math.random() * 900);
const angle = option('gpu', process.platform === 'win32' ? 'd3d11' : 'swiftshader');
// the panel is drawn by the graphics card, the page around it is not: each picture has to come back
// to the processor anyway, and waiting for the card takes a second
const chrome = spawn(candidates.find((c) => c && existsSync(c)), ['--headless=new', `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, `--use-angle=${angle}`, '--enable-unsafe-swiftshader', '--disable-gpu-compositing', '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--mute-audio', '--hide-scrollbars', '--window-size=1920,1080', 'about:blank'], { stdio: 'ignore' });
let socket, last = 0;
const waiting = new Map();
const call = (method, params = {}) => new Promise((yes, no) => { waiting.set(++last, [yes, no]); socket.send(JSON.stringify({ id: last, method, params })); });
async function run(expression) {
  const r = await call('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
  return r.result.value;
}
let encoder;
try {
  let tab;
  for (let i = 0; i < 80 && !tab; i++) { await sleep(150); try { tab = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === 'page'); } catch { /* not yet */ } }
  socket = new WebSocket(tab.webSocketDebuggerUrl);
  await new Promise((r) => { socket.onopen = r; });
  socket.onmessage = ({ data }) => {
    const m = JSON.parse(data);
    if (m.id) { const [yes, no] = waiting.get(m.id); waiting.delete(m.id); if (m.error) no(new Error(m.error.message)); else yes(m.result); }
    if (m.method === 'Runtime.exceptionThrown') console.warn('page:', m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text);
    if (m.method === 'Runtime.consoleAPICalled' && m.params.type !== 'log') console.warn('page:', ...m.params.args.map((a) => a.value ?? a.description));
  };
  await call('Runtime.enable');
  await call('Page.enable');
  await call('Emulation.setDeviceMetricsOverride', { width: 1920, height: 1080, deviceScaleFactor: 1, mobile: false });
  await call('Emulation.setTimezoneOverride', { timezoneId: 'Europe/Lisbon' });
  await call('Page.addScriptToEvaluateOnNewDocument', { source: readFileSync(join(root, 'demo/film/clock.js'), 'utf8') });
  await call('Page.navigate', { url: `http://127.0.0.1:${server.address().port}/film/?lang=${lang}` });
  let ready = false;
  for (let i = 0; i < 1500 && !ready; i++) { ready = await run('window.__film?.step?.(20); !!window.__film?.ready'); await sleep(10); }
  if (!ready) throw new Error('the film did not start');
  // the minute before the film: the graphs fill, and the panel prepares its pages
  for (let i = 0; i < 65; i++) { await run('__film.step(500), __film.step(500)'); await sleep(15); }

  const length = await run('__film.length');
  const from = +option('from', 0), to = Math.min(length, +option('to', stills.length ? Math.max(...stills) + 0.05 : length));
  const picture = async () => Buffer.from((await call('Page.captureScreenshot', { format: 'png', optimizeForSpeed: true })).data, 'base64');
  mkdirSync(stills.length ? target : dirname(target), { recursive: true });
  if (!stills.length) {
    encoder = spawn('ffmpeg', ['-y', '-loglevel', 'error', '-f', 'image2pipe', '-framerate', `${fps}`, '-c:v', 'png', '-i', '-', '-c:v', 'libx264', '-preset', 'medium', '-crf', '14', '-pix_fmt', 'yuv420p', '-color_primaries', 'bt709', '-color_trc', 'bt709', '-colorspace', 'bt709', '-vf', 'scale=out_color_matrix=bt709:out_range=tv', target], { stdio: ['pipe', 'inherit', 'inherit'] });
  }
  const began = Date.now();
  for (let i = 0; i / fps < to; i++) {
    const t = i / fps;
    await run(`__film.step(${1000 / fps}); __film.frame(${t})`);
    if (stills.length) {
      if (stills.some((s) => s >= t && s < t + 1 / fps)) writeFileSync(join(target, `${lang}-${t.toFixed(2).padStart(5, '0')}.png`), await picture());
    } else if (t >= from && !encoder.stdin.write(await picture())) await new Promise((r) => { encoder.stdin.once('drain', r); });
  }
  if (encoder) {
    encoder.stdin.end();
    await new Promise((r) => { encoder.once('close', r); });
    writeFileSync(target.replace(/\.\w+$/, '.json'), JSON.stringify(await run('__film.sounds')));
  }
  console.log(`${lang}: ${to - from} s in ${Math.round((Date.now() - began) / 1000)} s -> ${target}`);
} finally {
  try { await call('Browser.close'); } catch { /* it is gone */ }
  chrome.kill();
  server.close();
  await sleep(400);
  try { rmSync(profile, { recursive: true, force: true }); } catch { /* Chrome still holds a file */ }
}
