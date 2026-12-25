// The preview as the phone shows it, because it is the phone's own program, running in an iframe
// (panel/index.html, panel/panel.js). Where it cannot run - no WebGL, or an agent built without it
// (tools/build-panel) - `live.on` stays false and app.js draws its own approximation instead.

import { currentLang } from '/editor/i18n.js';

export const live = { on: false };

const $ = (sel) => document.querySelector(sel);
/** Screen of a common phone in landscape, until a paired one tells its own. */
const PHONE = { screen: [873, 393], lang: '' };

let hooks = {};
let win = null;
let phone = PHONE;
let layout = null;
/** What the panel already has, to send only changes. */
let sent = {};
/** Widget documents (tasks, timers, notes) that were asked for. */
const documents = new Set();
let told = false;

const send = (message) => { if (live.on) win.panel.send(message); };
function sendOnce(key, value, message) {
  if (sent[key] === value) return;
  sent[key] = value;
  send(message);
}

/** The size and language of the phone that was used last. */
async function findPhone() {
  try {
    const { phones } = await hooks.api('GET', '/api/phones');
    phone = phones.find((p) => p.screen?.[0] > p.screen?.[1] && p.screen[1] > 0) ?? PHONE;
  } catch { /* keep the common one */ }
  $('#canvas-wrap').style.aspectRatio = `${phone.screen[0]} / ${phone.screen[1]}`;
}

/** Put the grid of handles over the grid the panel has drawn. */
function placeHandles() {
  if (!layout) return;
  const [w, h] = layout.size, [x, y, cw, ch] = layout.content, half = layout.gap / 2;
  const cv = $('#canvas');
  const share = (part, whole) => `${100 * part / whole}%`;
  cv.style.inset = 'auto';
  cv.style.left = share(x + half, w);
  cv.style.top = share(y + half, h);
  cv.style.width = share(cw - layout.gap, w);
  cv.style.height = share(ch - layout.gap, h);
  cv.style.aspectRatio = 'auto';
  const scale = $('#canvas-wrap').clientWidth / w;
  $('#canvas-wrap').style.setProperty('--gap', `${layout.gap * scale}px`);
  $('#canvas-wrap').style.setProperty('--radius', `${hooks.radius() * scale}px`);
}

async function document_(page, widget) {
  const key = `${page}/${widget}`;
  if (documents.has(key)) return;
  documents.add(key);
  try {
    const d = await hooks.api('GET', `/api/widget-data/${encodeURIComponent(page)}/${encodeURIComponent(widget)}`);
    if (d && Object.keys(d).length) live.document({ page, widget, rev: 0, data: d });
  } catch { documents.delete(key); }
}

/** A page of the panel needs a feed that no widget shows (the programs behind the CPU load). */
async function feed(id) {
  try { live.feed(await hooks.api('GET', `/api/feed/${encodeURIComponent(id)}`)); } catch { /* it asks again */ }
}

/** Feeds of the draft that the saved settings do not have: a new widget shows real data at once. */
const drafts = new Set();
let draftTimer = 0;
function draftFeeds(ids) {
  clearTimeout(draftTimer);
  if (!hooks.dirty()) return; // they are on their way
  draftTimer = setTimeout(() => { // once the typing has stopped
    for (const id of ids.filter((x) => !drafts.has(x))) {
      drafts.add(id);
      hooks.api('GET', `/api/draft-feed/${encodeURIComponent(id)}`).then(hooks.feed, () => drafts.delete(id));
    }
  }, 700);
}

function receive(m) {
  if (m.type === 'layout') { layout = m; placeHandles(); }
  if (m.type === 'want') document_(m.page, m.widget);
  if (m.type === 'ask') feed(m.feed);
  if (m.type === 'missing') draftFeeds(m.feeds);
  if (m.type === 'page' && hooks.viewing()) { sent.page = m.page; hooks.showPage(m.page); }
  if ((m.type === 'action' || m.type === 'post') && !told) {
    told = true; // once is enough
    hooks.toast(currentLang() === 'ru'
      ? 'Это предпросмотр: команды на компьютер не отправляются'
      : 'This is a preview: nothing is sent to the computer');
  }
}

/** Start the panel; `false` when it cannot run here. */
export async function startLive(h) {
  hooks = h;
  await findPhone();
  const frame = document.createElement('iframe');
  frame.id = 'panel';
  frame.title = 'RustBox';
  frame.tabIndex = -1;
  frame.src = '/editor/panel/';
  $('#canvas-wrap').prepend(frame);
  try {
    await new Promise((done) => { frame.onload = done; });
    win = frame.contentWindow;
    if (!win.panel) throw new Error('no panel in this agent');
    win.panel.onmessage = receive;
    await win.panel.ready;
  } catch (e) {
    console.warn('the drawn preview is used:', e);
    frame.remove();
    $('#canvas-wrap').style.aspectRatio = '';
    return false;
  }
  live.on = true;
  win.addEventListener('keydown', (e) => { if (e.key === 'Escape') hooks.leave(); });
  new ResizeObserver(placeHandles).observe($('#canvas-wrap'));
  $('#center').classList.add('live');
  return true;
}

/** The draft, the page to show, and whether it is only looked at. */
live.update = (draft, pageId, viewing) => {
  const lang = phone.lang || currentLang();
  const look = { width: phone.screen[0], lang, edit: !viewing };
  sendOnce('look', JSON.stringify(look), { type: 'look', ...look });
  // a page that is switched off on the phone can still be edited
  const pages = draft.pages.map((p) => (p.id === pageId && p.enabled === false ? { ...p, enabled: true } : p));
  const config = { ...draft, pages };
  sendOnce('config', JSON.stringify(config), { type: 'config', config });
  sendOnce('page', pageId, { type: 'page', page: pageId });
  wallpaper(draft.theme.wallpaper);
};
live.state = (state) => send({ type: 'state', state });
live.feed = (feed) => send({ type: 'feed', feed });
live.document = (d) => { documents.add(`${d.page}/${d.widget}`); send({ type: 'data', page: d.page, widget: d.widget, rev: d.rev ?? 0, data: d.data }); };
live.pc = (pc) => sendOnce('pc', pc, { type: 'link', pc, wifi: true });

async function wallpaper(rev) {
  if (!rev || sent.wallpaper === rev) return;
  sent.wallpaper = rev;
  try {
    const bytes = new Uint8Array(await (await fetch(`/api/wallpaper?rev=${encodeURIComponent(rev)}`)).arrayBuffer());
    let text = '';
    for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    send({ type: 'wallpaper', rev, jpeg: btoa(text) });
  } catch { sent.wallpaper = null; }
}
