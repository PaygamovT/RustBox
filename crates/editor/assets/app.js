// RustBox editor: entry module. Vanilla ES modules, no build step.
import {
  clone, validate, sameConfig, canPlace, clampRect, findFreeSlot, nextId, uniquePageId,
  defaultOptions, pageFromTemplate,
} from '/editor/model.js';
import { renderPage } from '/editor/render.js';

const $ = (sel) => document.querySelector(sel);

/** Tiny element builder. */
function h(tag, props = {}, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue;
    if (k === 'class') el.className = v;
    else if (k === 'text') el.textContent = v;
    else if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k === 'dataset') Object.assign(el.dataset, v);
    else if (k === 'style') el.style.cssText = v;
    else if (k in el) el[k] = v;
    else el.setAttribute(k, v === true ? '' : v);
  }
  for (const kid of kids.flat()) if (kid != null) el.append(kid);
  return el;
}

// ---------------------------------------------------------------- state
const S = {
  info: null,
  online: false,
  server: null, // last saved Config
  draft: null, // Config being edited
  templates: [],
  defs: [],
  pageId: null,
  selId: null,
  serverErrors: [],
  externalCfg: null,
  live: { state: null, history: [], connected: false, lastEvent: 0 },
  saving: false,
};

const page = () => S.draft?.pages.find((p) => p.id === S.pageId) ?? null;
const sel = () => page()?.widgets.find((w) => w.id === S.selId) ?? null;
const defOf = (type) => S.defs.find((d) => d.type === type);
const isDirty = () => !!S.draft && !sameConfig(S.draft, S.server);

// ---------------------------------------------------------------- api
async function api(method, path, body) {
  const res = await fetch(path, {
    method,
    headers: body !== undefined ? { 'Content-Type': 'application/json' } : undefined,
    body: body !== undefined ? JSON.stringify(body) : undefined,
    cache: 'no-store',
  });
  let data = null;
  const text = await res.text();
  try { data = text ? JSON.parse(text) : null; } catch { data = null; }
  if (!res.ok) {
    const e = new Error(data?.error || `${method} ${path}: HTTP ${res.status}`);
    e.status = res.status;
    e.errors = Array.isArray(data?.errors) ? data.errors : String(data?.error || e.message).split('\n').filter(Boolean);
    throw e;
  }
  return data;
}

function toast(msg, kind = '') {
  const t = h('div', { class: `toast ${kind}`, text: msg });
  $('#toasts').append(t);
  setTimeout(() => t.remove(), kind === 'bad' ? 6000 : 3000);
}

// ---------------------------------------------------------------- header
function renderHeader() {
  const chips = $('#chips');
  chips.replaceChildren();
  const chip = (dot, ...kids) => chips.append(h('span', { class: 'chip' }, dot ? h('i', { class: `dot ${dot}` }) : null, ...kids));
  const live = S.live;
  const stalled = live.connected && Date.now() - live.lastEvent > 5000;
  chip(S.online && live.connected && !stalled ? 'ok' : S.online ? 'warn' : 'bad',
    h('b', { id: 'conn-state', text: !S.online ? 'Agent offline' : stalled ? 'Stream stalled' : live.connected ? 'Agent live' : 'Reconnecting...' }));
  if (S.info) {
    chip(null, h('b', { text: S.info.pc }), ` ${S.info.os} v${S.info.version}`);
    chip(null, 'USB ', h('b', { text: `:${S.info.usb_port}` }), ' Wi-Fi ', h('b', { text: `:${S.info.lan_port}` }));
  }
  const lan = S.server?.lan.enabled;
  chip(lan ? 'ok' : null, 'Wi-Fi ', h('b', { text: lan ? 'on' : 'off' }));
  if (S.server) chip(null, 'rev ', h('b', { text: S.server.config_rev }));
  const dirty = isDirty();
  $('#dirty').hidden = !dirty;
  $('#btn-save').disabled = !dirty || S.saving;
  $('#btn-revert').disabled = !dirty || S.saving;
  $('#live-state').textContent = live.state ? `(live, ${new Date(live.state.t).toLocaleTimeString()})` : '(waiting for data)';
}

function renderBanner() {
  const b = $('#banner');
  const errs = S.serverErrors;
  b.replaceChildren();
  if (errs.length) {
    b.className = 'banner';
    b.append(h('b', { text: errs.length === 1 ? 'Could not save:' : `Could not save (${errs.length} problems):` }),
      h('ul', {}, errs.map((e) => h('li', { text: e }))));
  } else if (S.externalCfg) {
    b.className = 'banner info';
    b.append(`The agent config changed elsewhere (rev ${S.externalCfg.config_rev}). `,
      h('button', { class: 'btn small', text: 'Load it', onclick: () => adopt(S.externalCfg) }),
      ' Saving now will overwrite it.');
  }
  b.hidden = !b.childNodes.length;
}

// ---------------------------------------------------------------- pages
function renderPages() {
  const ul = $('#pages');
  ul.replaceChildren();
  const pages = S.draft.pages;
  pages.forEach((p, i) => {
    const li = h('li', { class: p.id === S.pageId ? 'active' : '', dataset: { id: p.id } });
    const title = h('button', {
      class: 'title', text: p.title || p.id, title: `${p.id} - double-click to rename`,
      onclick: () => selectPage(p.id), ondblclick: () => rename(),
    });
    function rename() {
      const input = h('input', { type: 'text', value: p.title, 'aria-label': 'Page title' });
      let done = false;
      const commit = (ok) => {
        if (done) return;
        done = true;
        if (ok && input.value.trim()) { p.title = input.value.trim(); changed(); }
        renderPages(); renderCanvas();
      };
      input.addEventListener('keydown', (e) => { if (e.key === 'Enter') commit(true); if (e.key === 'Escape') commit(false); });
      input.addEventListener('blur', () => commit(true));
      title.replaceWith(input);
      input.focus(); input.select();
    }
    const btn = (text, tip, fn, extra = '') => h('button', {
      class: `btn icon ${extra}`, text, title: tip, 'aria-label': tip, dataset: { act: tip },
      onclick: (e) => { e.stopPropagation(); fn(e); },
    });
    const del = btn('✕', 'Delete page', (e) => {
      const b = e.currentTarget;
      if (pages.length <= 1) return toast('At least one page is required', 'bad');
      if (!b.classList.contains('confirm')) {
        b.classList.add('confirm'); b.textContent = '?';
        setTimeout(() => { b.classList.remove('confirm'); b.textContent = '✕'; }, 2500);
        return;
      }
      pages.splice(i, 1);
      if (S.pageId === p.id) { S.pageId = pages[Math.min(i, pages.length - 1)].id; S.selId = null; }
      changed(); renderAll();
    }, 'danger');
    li.append(title, h('span', { class: 'acts' },
      btn('▲', 'Move up', () => move(i, -1)), btn('▼', 'Move down', () => move(i, 1)),
      btn('⧉', 'Duplicate page', () => {
        const c = clone(p); c.title = `${p.title} copy`; c.id = uniquePageId(S.draft, c.title);
        pages.splice(i + 1, 0, c); S.pageId = c.id; S.selId = null; changed(); renderAll();
      }),
      btn('✎', 'Rename page', rename), del));
    ul.append(li);
  });
  function move(i, d) {
    const j = i + d;
    if (j < 0 || j >= pages.length) return;
    [pages[i], pages[j]] = [pages[j], pages[i]];
    changed(); renderPages();
  }
}

function selectPage(id) {
  S.pageId = id;
  S.selId = null;
  renderAll();
}

function openTemplateDialog() {
  const list = $('#tpl-list');
  const dlg = $('#tpl-dialog');
  const add = (p) => {
    S.draft.pages.push(p); S.pageId = p.id; S.selId = null;
    dlg.close(); changed(); renderAll();
  };
  list.replaceChildren(
    ...S.templates.map((t) => h('button', {
      class: 'tpl', type: 'button', dataset: { tpl: t.id }, onclick: () => add(pageFromTemplate(S.draft, t)),
    }, h('div', { class: 'ic', text: t.icon }), h('b', { text: t.title }), h('small', { text: t.desc }))),
    h('button', {
      class: 'tpl', type: 'button', dataset: { tpl: 'blank' },
      onclick: () => add({ id: uniquePageId(S.draft, 'page'), title: 'New page', widgets: [] }),
    }, h('div', { class: 'ic', text: '➕' }), h('b', { text: 'Blank page' }), h('small', { text: 'Start from an empty grid' })),
  );
  dlg.showModal();
}

// ---------------------------------------------------------------- palette
function renderPalette() {
  const pal = $('#palette');
  pal.replaceChildren(...S.defs.map((d) => h('button', {
    class: 'pal', draggable: true, type: 'button', dataset: { type: d.type }, title: `Add ${d.name}`,
    onclick: () => addWidget(d),
    ondragstart: (e) => { e.dataTransfer.setData('text/x-rustbox-widget', d.type); e.dataTransfer.effectAllowed = 'copy'; },
  }, h('b', { text: d.name }), h('small', { text: `${d.w}x${d.h}` }))));
}

function addWidget(def, at) {
  const p = page();
  if (!p) return;
  const grid = S.draft.grid;
  let r;
  if (at) {
    const c = clampRect({ x: at.x, y: at.y, w: def.w, h: def.h }, grid);
    if (canPlace(p, grid, c)) r = c;
  }
  r = r ?? findFreeSlot(p, grid, def.w, def.h);
  if (!r) return toast('No free space on this page', 'bad');
  const w = { id: nextId('w', p.widgets.map((x) => x.id)), type: def.type, ...r, options: defaultOptions(def) };
  p.widgets.push(w);
  S.selId = w.id;
  changed(); renderCanvas(); renderWidgetPanel();
}

function deleteSelected() {
  const p = page();
  if (!p || !S.selId) return;
  p.widgets = p.widgets.filter((w) => w.id !== S.selId);
  S.selId = null;
  changed(); renderCanvas(); renderWidgetPanel();
}

// ---------------------------------------------------------------- canvas (editor grid)
function placeStyle(el, w, grid) {
  el.style.left = `calc(${w.x} * 100% / ${grid.cols})`;
  el.style.top = `calc(${w.y} * 100% / ${grid.rows})`;
  el.style.width = `calc(${w.w} * 100% / ${grid.cols})`;
  el.style.height = `calc(${w.h} * 100% / ${grid.rows})`;
}

function renderCanvas() {
  const cv = $('#canvas');
  const grid = S.draft.grid;
  const p = page();
  $('#page-title').textContent = p ? `- ${p.title}` : '';
  cv.style.setProperty('--cols', grid.cols);
  cv.style.setProperty('--rows', grid.rows);
  cv.style.aspectRatio = `${grid.cols} / ${grid.rows}`;
  cv.replaceChildren();
  for (const w of p?.widgets ?? []) {
    const d = defOf(w.type);
    const el = h('div', { class: `cw ${w.id === S.selId ? 'sel' : ''}`, dataset: { id: w.id, type: w.type } },
      h('div', { class: 'box' }, h('b', { text: d?.name ?? w.type }), h('small', { text: `${w.w}x${w.h} @ ${w.x},${w.y}` }),
        h('span', { class: 'handle', dataset: { handle: '1' } })));
    placeStyle(el, w, grid);
    cv.append(el);
  }
}

function cellAt(cv, ev) {
  const r = cv.getBoundingClientRect();
  const { cols, rows } = S.draft.grid;
  return {
    x: Math.min(cols - 1, Math.max(0, Math.floor(((ev.clientX - r.left) / r.width) * cols))),
    y: Math.min(rows - 1, Math.max(0, Math.floor(((ev.clientY - r.top) / r.height) * rows))),
  };
}

function setupCanvas() {
  const cv = $('#canvas');
  cv.addEventListener('pointerdown', (ev) => {
    const el = ev.target.closest('.cw');
    if (!el || ev.button !== 0) {
      if (!el && S.selId) { S.selId = null; renderCanvas(); renderWidgetPanel(); }
      return;
    }
    const w = page().widgets.find((x) => x.id === el.dataset.id);
    const resize = !!ev.target.closest('[data-handle]');
    if (S.selId !== w.id) {
      S.selId = w.id;
      for (const n of cv.children) n.classList.toggle('sel', n === el);
      renderWidgetPanel();
    }
    cv.focus({ preventScroll: true });
    ev.preventDefault();
    const grid = S.draft.grid;
    const rect = cv.getBoundingClientRect();
    const cw = rect.width / grid.cols, ch = rect.height / grid.rows;
    const start = { px: ev.clientX, py: ev.clientY, x: w.x, y: w.y, w: w.w, h: w.h };
    let moved = false;
    el.classList.add('dragging');
    el.setPointerCapture(ev.pointerId);
    const onMove = (e) => {
      const dx = Math.round((e.clientX - start.px) / cw), dy = Math.round((e.clientY - start.py) / ch);
      const cand = resize
        ? {
          x: start.x, y: start.y,
          w: Math.min(Math.max(1, start.w + dx), grid.cols - start.x),
          h: Math.min(Math.max(1, start.h + dy), grid.rows - start.y),
        }
        : clampRect({ x: start.x + dx, y: start.y + dy, w: start.w, h: start.h }, grid);
      if (cand.x === w.x && cand.y === w.y && cand.w === w.w && cand.h === w.h) { el.classList.remove('blocked'); return; }
      if (canPlace(page(), grid, cand, w.id)) {
        Object.assign(w, cand);
        el.classList.remove('blocked');
        placeStyle(el, w, grid);
        el.querySelector('small').textContent = `${w.w}x${w.h} @ ${w.x},${w.y}`;
        moved = true;
        changed();
      } else {
        el.classList.add('blocked'); // rejected: stays at the last valid cell
      }
    };
    const onUp = () => {
      el.classList.remove('dragging', 'blocked');
      el.removeEventListener('pointermove', onMove);
      el.removeEventListener('pointerup', onUp);
      el.removeEventListener('pointercancel', onUp);
      if (moved) { changed(); renderWidgetPanel(); }
    };
    el.addEventListener('pointermove', onMove);
    el.addEventListener('pointerup', onUp);
    el.addEventListener('pointercancel', onUp);
  });

  cv.addEventListener('dragover', (e) => {
    if ([...e.dataTransfer.types].includes('text/x-rustbox-widget')) { e.preventDefault(); cv.classList.add('dropping'); }
  });
  cv.addEventListener('dragleave', () => cv.classList.remove('dropping'));
  cv.addEventListener('drop', (e) => {
    cv.classList.remove('dropping');
    const def = defOf(e.dataTransfer.getData('text/x-rustbox-widget'));
    if (!def) return;
    e.preventDefault();
    addWidget(def, cellAt(cv, e));
  });

  cv.addEventListener('keydown', (e) => {
    const w = sel();
    if (!w) return;
    if (e.key === 'Delete' || e.key === 'Backspace') { e.preventDefault(); deleteSelected(); return; }
    const d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (!d) return;
    e.preventDefault();
    const cand = e.shiftKey ? { x: w.x, y: w.y, w: w.w + d[0], h: w.h + d[1] } : { x: w.x + d[0], y: w.y + d[1], w: w.w, h: w.h };
    if (canPlace(page(), S.draft.grid, cand, w.id)) {
      Object.assign(w, cand); changed(); renderCanvas(); renderWidgetPanel(); cv.focus();
    }
  });
}

// ---------------------------------------------------------------- right panels
function field(label, ...kids) {
  return h('div', { class: 'field' }, h('label', { text: label }), h('div', { class: 'row' }, ...kids));
}

function renderWidgetPanel() {
  const panel = $('#widget-panel');
  const w = sel();
  panel.replaceChildren(h('h2', {}, 'Widget',
    w ? h('button', { class: 'btn small danger', id: 'btn-del-widget', text: 'Delete', onclick: deleteSelected }) : null));
  if (!w) { panel.append(h('p', { class: 'hint', text: 'Select a widget on the grid to edit it.' })); return; }
  const def = defOf(w.type);
  panel.append(h('p', { class: 'muted', text: `${def?.name ?? w.type} (${w.id})` }));
  const rect = h('div', { class: 'rect' });
  for (const k of ['x', 'y', 'w', 'h']) {
    const input = h('input', { type: 'number', value: w[k], min: k === 'w' || k === 'h' ? 1 : 0, dataset: { rect: k }, 'aria-label': k });
    input.addEventListener('change', () => {
      const cand = { x: w.x, y: w.y, w: w.w, h: w.h, [k]: Number(input.value) };
      if (canPlace(page(), S.draft.grid, cand, w.id)) { Object.assign(w, cand); changed(); renderCanvas(); }
      else { input.value = w[k]; toast('That position is out of the grid or overlaps another widget', 'bad'); }
    });
    rect.append(h('div', {}, h('label', { text: k.toUpperCase() }), input));
  }
  panel.append(rect);
  if (!def) { panel.append(h('p', { class: 'hint', text: 'No definition for this widget type.' })); return; }
  if (!def.options.length) panel.append(h('p', { class: 'hint', text: 'This widget has no options.' }));
  for (const o of def.options) {
    const cur = w.options?.[o.key] ?? o.default;
    const set = (v) => { w.options = w.options || {}; w.options[o.key] = v; changed(); };
    let ctl;
    if (o.kind === 'enum') {
      ctl = h('select', { dataset: { opt: o.key }, onchange: (e) => set(e.target.value) },
        o.values.map((v) => h('option', { value: v, text: v, selected: v === cur })));
    } else if (o.kind === 'bool') {
      ctl = h('input', { type: 'checkbox', checked: !!cur, dataset: { opt: o.key }, onchange: (e) => set(e.target.checked) });
    } else if (o.kind === 'multi') {
      const chosen = new Set(Array.isArray(cur) ? cur : []);
      ctl = h('div', { class: 'multi', dataset: { opt: o.key } }, o.values.map((v) => h('label', {},
        h('input', {
          type: 'checkbox', checked: chosen.has(v), value: v,
          onchange: (e) => { if (e.target.checked) chosen.add(v); else chosen.delete(v); set(o.values.filter((x) => chosen.has(x))); },
        }), v)));
    } else if (o.kind === 'number') {
      ctl = h('input', { type: 'number', value: cur ?? 0, dataset: { opt: o.key }, onchange: (e) => set(Number(e.target.value)) });
    } else {
      ctl = h('input', { type: 'text', value: cur ?? '', dataset: { opt: o.key }, oninput: (e) => set(e.target.value) });
    }
    panel.append(field(o.key.replace(/_/g, ' '), ctl));
  }
}

const HEX = /^#[0-9a-fA-F]{6}$/;

function renderThemePanel() {
  const panel = $('#theme-panel');
  const t = S.draft.theme;
  panel.replaceChildren(h('h2', { text: 'Theme' }));
  for (const [key, label] of [['bg', 'Background'], ['fg', 'Text'], ['accent', 'Accent']]) {
    const color = h('input', { type: 'color', value: HEX.test(t[key]) ? t[key] : '#000000', dataset: { theme: key } });
    const text = h('input', { type: 'text', value: t[key], maxLength: 7, 'aria-label': `${label} hex` });
    color.addEventListener('input', () => { t[key] = color.value; text.value = color.value; changed(); });
    text.addEventListener('input', () => { if (HEX.test(text.value)) { t[key] = text.value; color.value = text.value; changed(); } });
    panel.append(field(label, color, text));
  }
  for (const [key, label, max] of [['radius', 'Corner radius', 40], ['gap', 'Gap', 24]]) {
    const out = h('span', { text: `${t[key]}px`, style: 'width:40px;text-align:right' });
    const r = h('input', { type: 'range', min: 0, max, value: t[key], dataset: { theme: key } });
    r.addEventListener('input', () => { t[key] = Number(r.value); out.textContent = `${t[key]}px`; changed(); });
    panel.append(field(label, r, out));
  }
}

function renderGeneralPanel() {
  const panel = $('#general-panel');
  const input = h('input', {
    type: 'text', id: 'ping-host', value: S.draft.ping_host, placeholder: '1.1.1.1',
    oninput: (e) => { S.draft.ping_host = e.target.value; changed(); },
  });
  panel.replaceChildren(h('h2', { text: 'General' }), field('Ping host', input),
    h('p', { class: 'hint', text: 'Host used by the Ping widget (TCP connect time on port 443).' }));
}

function renderWifiPanel() {
  const panel = $('#wifi-panel');
  const savedOn = S.server.lan.enabled;
  const same = S.draft.lan.enabled === savedOn;
  const cb = h('input', {
    type: 'checkbox', id: 'lan-enabled', checked: S.draft.lan.enabled,
    onchange: (e) => { S.draft.lan.enabled = e.target.checked; changed(); renderWifiPanel(); },
  });
  const btn = h('button', { class: 'btn', id: 'btn-pair', text: 'Pair a phone', disabled: !(savedOn && same), onclick: startPair });
  panel.replaceChildren(h('h2', { text: 'Wi-Fi' }),
    h('label', { class: 'check' }, cb, 'Allow phones over Wi-Fi (LAN)'), btn,
    h('p', {
      class: 'hint',
      text: !same ? 'Save the change first, then pair.' : savedOn ? 'Shows a QR code and a one-time code valid for 2 minutes.' : 'Enable Wi-Fi and save to pair a phone.',
    }));
}

// ---------------------------------------------------------------- pairing
const pair = { timer: null, attempt: null, done: true, base: 0, n: 0 };

function stopPairTimers() { clearInterval(pair.timer); pair.timer = null; }

async function startPair() {
  const dlg = $('#pair-dialog'), body = $('#pair-body');
  stopPairTimers();
  pair.done = false; pair.n = 0;
  body.replaceChildren(h('h3', { text: 'Pair a phone' }), h('p', { class: 'muted', text: 'Starting...' }));
  if (!dlg.open) dlg.showModal();
  let p;
  try { p = await api('POST', '/api/pair/start'); } catch (e) {
    pair.done = true;
    body.replaceChildren(h('h3', { text: 'Pair a phone' }), h('p', { class: 'bad', id: 'pair-error', text: e.message }));
    return;
  }
  pair.attempt = p.attempt;
  try { pair.base = (await api('GET', '/api/pair/status')).claims ?? 0; } catch { pair.base = 0; }
  const svg = p.qr ? `data:image/svg+xml;charset=utf-8,${encodeURIComponent(p.qr)}` : '';
  const left = h('b', { id: 'pair-left' });
  const status = h('p', { id: 'pair-status', class: 'muted', text: 'Waiting for the phone...' });
  body.replaceChildren(h('h3', { text: 'Pair a phone' }), h('div', { class: 'pair' },
    svg ? h('img', { src: svg, alt: 'Pairing QR code', id: 'pair-qr' }) : h('div'),
    h('div', {},
      h('p', { class: 'muted', text: 'Scan the QR code in the RustBox phone app, or type this code:' }),
      h('div', { class: 'code', id: 'pair-code', text: p.code }),
      h('p', { class: 'muted', text: 'Confirm the phone shows the same check string:' }),
      h('p', { class: 'check', id: 'pair-check', text: p.check }),
      h('p', { class: 'muted' }, 'Host ', h('b', { text: `${(p.hosts || []).join(', ') || '?'}:${p.port}` }), ' - expires in ', left),
      status)));
  const tick = async () => {
    if (pair.done) return;
    const remain = Math.max(0, Math.round((p.expires_at - Date.now()) / 1000));
    left.textContent = `${Math.floor(remain / 60)}:${String(remain % 60).padStart(2, '0')}`;
    if (remain <= 0) {
      pair.done = true; stopPairTimers();
      status.className = 'bad'; status.textContent = 'Code expired.';
      status.after(h('button', { class: 'btn', id: 'pair-again', text: 'New code', onclick: startPair }));
      return;
    }
    pair.n += 1;
    if (pair.n % 2 === 0) {
      try {
        const s = await api('GET', '/api/pair/status');
        if ((s.claims ?? 0) > pair.base && !pair.done) {
          pair.done = true; stopPairTimers();
          status.className = 'ok'; status.textContent = 'Phone paired successfully.';
          toast('Phone paired', 'ok');
        }
      } catch { /* transient */ }
    }
  };
  tick();
  pair.timer = setInterval(tick, 1000);
}

async function closePair() {
  const wasActive = !pair.done;
  pair.done = true; stopPairTimers();
  $('#pair-dialog').close();
  if (wasActive && pair.attempt != null) {
    try { await api('POST', '/api/pair/cancel', { attempt: pair.attempt }); } catch { /* ignore */ }
  }
}

// ---------------------------------------------------------------- preview + change tracking
function renderPreview() {
  if (!S.draft) return;
  renderPage($('#preview'), S.draft, page(), S.live.state, S.live.history);
}

let rafPending = false;
/** Draft changed: refresh header (dirty flag) and preview, coalesced per frame. */
function changed() {
  if (rafPending) return;
  rafPending = true;
  requestAnimationFrame(() => {
    rafPending = false;
    renderHeader();
    renderPreview();
  });
}

function renderAll() {
  if (!S.draft) return;
  if (!page()) S.pageId = S.draft.pages[0]?.id ?? null;
  renderHeader(); renderBanner(); renderPages(); renderPalette(); renderCanvas();
  renderWidgetPanel(); renderThemePanel(); renderGeneralPanel(); renderWifiPanel(); renderPreview();
}

function adopt(cfg) {
  S.server = clone(cfg);
  S.draft = clone(cfg);
  S.externalCfg = null;
  if (!page()) S.pageId = S.draft.pages[0]?.id ?? null;
  if (!sel()) S.selId = null;
  renderAll();
}

async function save() {
  S.serverErrors = [];
  const local = validate(S.draft);
  if (local.length) { S.serverErrors = local; renderBanner(); return; }
  S.saving = true; renderHeader();
  try {
    let cfg = await api('PUT', '/api/config', S.draft);
    if (!cfg || !Array.isArray(cfg.pages)) cfg = await api('GET', '/api/config');
    adopt(cfg);
    toast('Saved', 'ok');
  } catch (e) {
    S.serverErrors = e.errors?.length ? e.errors : [e.message];
    renderBanner();
  } finally { S.saving = false; renderHeader(); }
}

function revert() {
  S.serverErrors = [];
  adopt(S.server);
}

// ---------------------------------------------------------------- live stream
function connectStream() {
  const es = new EventSource('/api/stream');
  const L = S.live;
  es.onopen = () => { L.connected = true; S.online = true; L.lastEvent = Date.now(); renderHeader(); };
  es.onerror = () => { L.connected = false; renderHeader(); };
  es.addEventListener('hello', (e) => { S.info = JSON.parse(e.data); S.online = true; L.lastEvent = Date.now(); renderHeader(); });
  es.addEventListener('stats', (e) => {
    const st = JSON.parse(e.data);
    L.state = st; L.lastEvent = Date.now(); L.connected = true; S.online = true;
    L.history.push(st);
    if (L.history.length > 60) L.history.shift();
    renderHeader(); renderPreview();
  });
  es.addEventListener('config', (e) => {
    const cfg = JSON.parse(e.data);
    if (!S.server || cfg.config_rev <= S.server.config_rev) return;
    if (isDirty()) { S.externalCfg = cfg; renderBanner(); } else { adopt(cfg); toast('Config updated elsewhere'); }
  });
}

async function boot() {
  $('#btn-save').addEventListener('click', save);
  $('#btn-revert').addEventListener('click', revert);
  $('#btn-add-page').addEventListener('click', openTemplateDialog);
  $('#pair-close').addEventListener('click', closePair);
  $('#pair-dialog').addEventListener('cancel', (e) => { e.preventDefault(); closePair(); });
  setupCanvas();
  window.addEventListener('beforeunload', (e) => { if (isDirty()) { e.preventDefault(); e.returnValue = ''; } });
  document.addEventListener('keydown', (e) => {
    if ((e.ctrlKey || e.metaKey) && e.key === 's') { e.preventDefault(); if (isDirty()) save(); }
  });
  setInterval(() => { renderHeader(); if (!S.live.state || Date.now() - S.live.lastEvent > 1500) renderPreview(); }, 1000);
  try {
    const [info, cfg, templates, defs] = await Promise.all([
      api('GET', '/api/info'), api('GET', '/api/config'), api('GET', '/api/templates'), api('GET', '/api/widgets'),
    ]);
    S.info = info; S.online = true; S.templates = templates; S.defs = defs;
    adopt(cfg);
  } catch (e) {
    S.online = false; renderHeader();
    const b = $('#banner');
    b.className = 'banner'; b.hidden = false;
    b.textContent = `Cannot reach the agent: ${e.message}`;
    return;
  }
  connectStream();
}

boot();
