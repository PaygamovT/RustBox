// RustBox editor: entry module. Vanilla ES modules, no build step.
import {
  clone, validate, sameConfig, canPlace, clampRect, findFreeSlot, nextId, uniquePageId,
  defaultOptions, pageFromTemplate, minSize, groupDefs, optionVisible, checkOption, resolveFeedIds,
  placeLabel, placeValue,
} from '/editor/model.js';
import { renderPage, optionControlFor } from '/editor/render.js';
import { t, loadLang, currentLang, widgetText, labelText, hintText, choiceText } from '/editor/i18n.js';
import { initSettings, refreshSettings, closePair } from '/editor/settings.js';
import { live, startLive } from '/editor/live.js';

const $ = (sel) => document.querySelector(sel);
const DEV = new URLSearchParams(location.search).get('dev') === '1';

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
  live: { state: null, history: [], connected: false, lastEvent: 0, feeds: {} },
  saving: false,
  secrets: [], // names only; values never reach the browser
  secretsOk: true,
  feedInfo: {}, // GET /api/feeds by id
  search: '',
  wdata: null, // { page, widget, rev } of the open widget-data editor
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
  const dialog = $('dialog[open]');
  if (dialog) {
    t.classList.add('floating');
    dialog.append(t);
  } else $('#toasts').append(t);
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
    h('b', { id: 'conn-state', text: !S.online ? t('e.chip.offline') : stalled ? t('e.chip.stalled') : live.connected ? t('e.chip.live') : t('e.chip.reconnecting') }));
  if (S.info) {
    chip(null, h('b', { text: S.info.pc, title: `${S.info.os} v${S.info.version} · USB :${S.info.usb_port} · Wi-Fi :${S.info.lan_port}` }));
    const up = S.info.update;
    if (up && up.available) chip('warn', 'Update ', h('b', { text: up.latest }), ' available', up.url ? h('a', { href: up.url, target: '_blank', rel: 'noopener noreferrer', text: ' details' }) : '');
    else if (up && up.error) chip(null, 'Update check failed');
  }
  const lan = S.server?.lan.enabled;
  chip(lan ? 'ok' : null, `${t('e.chip.lan')} `, h('b', { text: lan ? t('e.chip.on') : t('e.chip.off') }));
  if (S.server) chip(null, `${t('e.chip.rev')} `, h('b', { text: S.server.config_rev }));
  const dirty = isDirty();
  $('#undo').disabled = !undoStack.length || S.saving;
  $('#redo').disabled = !redoStack.length || S.saving;
  $('#dirty').hidden = !dirty;
  $('#btn-save').disabled = !dirty || S.saving;
  $('#btn-revert').disabled = !dirty || S.saving;
  $('#live-state').textContent = live.state ? t('e.preview.live', { time: new Date(live.state.t).toLocaleTimeString() }) : t('e.preview.wait');
}

function renderBanner() {
  const b = $('#banner');
  const errs = S.serverErrors;
  b.replaceChildren();
  if (errs.length) {
    b.className = 'banner';
    b.append(h('b', { text: errs.length === 1 ? t('e.err.cannot_save') : t('e.err.cannot_save_n', { n: errs.length }) }),
      h('ul', {}, errs.map((e) => h('li', { text: e }))));
  } else if (S.externalCfg) {
    b.className = 'banner info';
    b.append(`${t('e.err.external', { rev: S.externalCfg.config_rev })} `,
      h('button', { class: 'btn small', text: t('e.err.external_load'), onclick: () => adopt(S.externalCfg) }),
      ` ${t('e.err.external_warn')}`);
  }
  b.hidden = !b.childNodes.length;
}

// ---------------------------------------------------------------- pages
function renderPages() {
  const ul = $('#pages');
  ul.replaceChildren();
  const pages = S.draft.pages;
  pages.forEach((p, i) => {
    const li = h('li', {
      class: [p.id === S.pageId ? 'active' : '', p.enabled === false ? 'page-hidden' : '', p.sub_page ? 'sub-page' : ''].join(' '),
      dataset: { id: p.id },
      ondragover: e => {
        if (e.dataTransfer.types.includes('application/x-rustbox-page')) e.preventDefault();
      },
      ondrop: e => {
        const id = e.dataTransfer.getData('application/x-rustbox-page');
        const from = pages.findIndex(pg => pg.id === id);
        if (from < 0 || from === i) return;
        e.preventDefault();
        pages.splice(i, 0, ...pages.splice(from, 1));
        changed(); renderPages();
      }
    });
    const title = h('button', {
      class: 'title', text: [p.icon, p.title || p.id].filter(Boolean).join(' '),
      title: `${p.id} - ${t('e.page.rename_hint')}`, draggable: true,
      ondragstart: e => { e.dataTransfer.setData('application/x-rustbox-page', p.id); e.dataTransfer.effectAllowed = 'move'; },
      onclick: () => selectPage(p.id), ondblclick: () => rename(),
    });
    function rename() {
      const input = h('input', { type: 'text', value: p.title, 'aria-label': t('e.page.title_label') });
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
      class: `btn icon ${extra}`, text, title: t(TIPS[tip]), 'aria-label': t(TIPS[tip]), dataset: { act: tip },
      onclick: (e) => { e.stopPropagation(); fn(e); },
    });
    const del = btn('✕', 'Delete page', (e) => {
      const b = e.currentTarget;
      if (pages.length <= 1) return toast(t('e.page.last'), 'bad');
      if (!b.classList.contains('confirm')) {
        b.classList.add('confirm'); b.textContent = '?';
        setTimeout(() => { b.classList.remove('confirm'); b.textContent = '✕'; }, 2500);
        return;
      }
      pages.splice(i, 1);
      if (S.pageId === p.id) { S.pageId = pages[Math.min(i, pages.length - 1)].id; S.selId = null; }
      changed(); renderAll();
    }, 'danger');
    const root = pages.find(pg => pg.enabled !== false && !pg.sub_page && pg.id === S.draft.display?.home_page)
      || pages.find(pg => pg.enabled !== false && !pg.sub_page);
    li.append(...[h('span', { class: 'page-num', text: String(i + 1).padStart(2, '0') }), title,
      root === p ? h('span', { class: 'page-marker', text: '⌂', title: currentLang() === 'ru' ? 'Домашняя страница' : 'Home page' }) : null,
      p.enabled === false ? h('span', { class: 'page-marker', text: '◌', title: currentLang() === 'ru' ? 'Скрыта' : 'Hidden' }) : null,
      p.sub_page ? h('span', { class: 'page-marker', text: '↳', title: currentLang() === 'ru' ? 'Подстраница' : 'Subpage' }) : null,
      h('span', { class: 'acts' },
      btn('▲', 'Move up', () => move(i, -1)), btn('▼', 'Move down', () => move(i, 1)),
      btn('⧉', 'Duplicate page', () => {
        const c = clone(p); c.title = `${p.title} ${t('e.page.copy_suffix')}`; c.id = uniquePageId(S.draft, c.title);
        pages.splice(i + 1, 0, c); S.pageId = c.id; S.selId = null; changed(); renderAll();
      }),
      btn('✎', 'Rename page', rename), del)].filter(Boolean));
    ul.append(li);
  });
  function move(i, d) {
    const j = i + d;
    if (j < 0 || j >= pages.length) return;
    [pages[i], pages[j]] = [pages[j], pages[i]];
    changed(); renderPages();
  }
}

const TIPS = {
  'Delete page': 'e.page.delete', 'Move up': 'e.page.up', 'Move down': 'e.page.down',
  'Duplicate page': 'e.page.dup', 'Rename page': 'e.page.rename',
};

function selectPage(id) {
  S.pageId = id;
  S.selId = null;
  renderAll();
  $('#pages .active')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
}

/** Switch the editor (and, after Save, the panel) language to the draft's `theme.lang`. */
async function applyLang(code) {
  await loadLang(code ?? S.draft?.theme?.lang ?? 'auto');
  if (S.draft) { renderAll(); refreshSettings(); }
}

function tplChips(t) {
  const counts = new Map();
  for (const w of t.widgets) counts.set(w.type, (counts.get(w.type) ?? 0) + 1);
  return h('div', { class: 'tchips' }, [...counts].map(([type, n]) => h('span', {
    class: `tchip${defOf(type) ? '' : ' pending'}`, dataset: { type }, text: `${defOf(type)?.name ?? type}${n > 1 ? ` \u00d7${n}` : ''}`,
  })));
}

function openTemplateDialog() {
  const list = $('#tpl-list');
  const dlg = $('#tpl-dialog');
  const add = (p) => {
    p.accent ??= ''; p.tint ??= '';
    S.draft.pages.push(p); S.pageId = p.id; S.selId = null;
    dlg.close(); changed(); renderAll();
  };
  list.replaceChildren(
    ...S.templates.map((tp) => h('button', {
      class: 'tpl', type: 'button', dataset: { tpl: tp.id }, onclick: () => {
        add(pageFromTemplate(S.draft, tp, S.defs));
        if (tp.pending_types?.length) toast(t('e.tpl.left_out', { list: tp.pending_types.join(', ') }), 'ok');
      },
    }, h('div', { class: 'ic', text: tp.icon }), h('b', { text: tp.title }), h('small', { text: tp.desc }), tplChips(tp),
    tp.pending_types?.length ? h('small', { class: 'tpl-pending', text: t('e.tpl.pending', { n: tp.pending_types.length }) }) : null)),
    h('button', {
      class: 'tpl', type: 'button', dataset: { tpl: 'blank' },
      onclick: () => add({ id: uniquePageId(S.draft, 'page'), title: t('e.page.new'), widgets: [], accent: '', tint: '' }),
    }, h('div', { class: 'ic', text: '+' }), h('b', { text: t('e.tpl.blank') }), h('small', { text: t('e.tpl.blank_desc') })),
  );
  list.prepend(list.lastElementChild);
  const search = $('#tpl-search');
  search.value = '';
  search.oninput = () => {
    const q = search.value.trim().toLowerCase();
    for (const b of list.children) b.hidden = !!q && !b.textContent.toLowerCase().includes(q) && b.dataset.tpl !== 'blank';
  };
  dlg.showModal();
}

// ---------------------------------------------------------------- palette
const categoryLabels = {
  Computer: 'Компьютер', 'AI & code': 'ИИ и код', 'Control Deck': 'Управление',
  Time: 'Время', Personal: 'Личное', 'Weather & sky': 'Погода и небо', 'Web & data': 'Интернет и данные', Layout: 'Разметка',
};
function widgetName(w) {
  if (['quotas', 'codexbar'].includes(w.type) && w.options?.providers?.length === 1) {
    const provider = w.options.providers[0];
    if (provider === 'codex' || provider === 'claude') {
      const name = provider === 'codex' ? 'Codex' : 'Claude';
      return currentLang() === 'ru' ? `Лимиты ${name}` : `${name} limits`;
    }
  }
  if (w.type === 'stat' && w.options?.metric) {
    if (currentLang() === 'ru' && w.options.metric === 'net') return 'Сеть';
    return String(w.options.metric).toUpperCase();
  }
  if (widgetText(w.type)) return widgetText(w.type)[0];
  const key = { 'audio-inputs': 'p.audio.in', 'audio-outputs': 'p.audio.out', 'audio-mixer': 'p.mixer', brightness: 'p.light' }[w.type];
  if (key) return t(key);
  return defOf(w.type)?.name ?? w.type;
}
/** Description of a widget type in the editor's language. */
const widgetDesc = (def) => widgetText(def?.type)?.[1] || def?.desc || '';
const iconPaths = {
  stat: 'M4 20V11M12 20V4M20 20v-6',
  gauge: 'M3 18a10 10 0 1 1 18 0M12 14l5-6',
  chart: 'M3 3v17h18M6 15l4-6 4 3 6-7',
  net: 'M6 20V4L2 8m4-4 4 4m8-4v16l4-4m-4 4-4-4',
  meters: 'M3 5h18v5H3zM3 14h18v5H3zM6 7h4m-4 9h7',
  clock: 'M12 2a10 10 0 1 0 .01 0M12 6v6l4 2',
  media: 'M4 4h16v16H4zM10 8l6 4-6 4z',
  brightness: 'M12 7a5 5 0 1 0 .01 0M12 1v2m0 18v2M1 12h2m18 0h2M4 4l2 2m12 12 2 2M4 20l2-2M18 6l2-2',
  'audio-outputs': 'M3 9h4l6-5v16l-6-5H3zM17 8q4 4 0 8m3-11q6 7 0 14',
  'audio-inputs': 'M9 5a3 3 0 0 1 6 0v6a3 3 0 0 1-6 0zM5 10a7 7 0 0 0 14 0m-7 7v5m-3 0h6',
  'audio-mixer': 'M5 4v4m0 4v8m-2-10h4m5-6v10m0 4v2m-2-4h4m5-12v3m0 4v9m-2-11h4',
  quotas: 'M4 10a8 8 0 0 1 16 0M2 14a10 9 0 0 0 20 0M12 7v2m0 6v2',
};
function widgetIcon(type) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  const path = document.createElementNS(svg.namespaceURI, 'path');
  path.setAttribute('d', iconPaths[type] || (type.endsWith('-quota') ? iconPaths.quotas : 'M3 3h18v18H3zM3 10h18M10 10v11'));
  svg.setAttribute('class', 'pic');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('aria-hidden', 'true');
  svg.append(path);
  return svg;
}
const expanded = new Set(['Computer']);
function renderPalette() {
  const pal = $('#palette');
  const defs = S.defs.map((d) => ({ ...d, name: widgetName({ type: d.type }), desc: widgetDesc(d) }));
  const groups = groupDefs(defs, { dev: DEV, q: S.search });
  const featured = ['stat', 'gauge', 'chart', 'meters', 'clock', 'media', 'codex-quota', 'claude-quota', 'quotas', 'audio-mixer'];
  const rank = d => featured.includes(d.type) ? featured.indexOf(d.type) : featured.length;
  for (const [, items] of groups) items.sort((a, b) => rank(a) - rank(b));
  if (!groups.length) { pal.replaceChildren(h('p', { class: 'hint', text: S.search ? t('e.pal.none') : t('e.pal.empty') })); return; }
  pal.replaceChildren(...groups.map(([cat, defs]) => h('details', { class: 'pgroup', open: !!S.search || expanded.has(cat), dataset: { cat },
    ontoggle: (e) => {
      if (S.search || !e.target.isConnected) return;
      if (e.target.open) expanded.add(cat); else expanded.delete(cat);
    } },
    h('summary', {}, currentLang() === 'ru' ? categoryLabels[cat] || cat : cat, h('span', { class: 'count', text: String(defs.length) })),
    h('div', { class: 'pitems' }, defs.map((d) => h('button', {
      class: 'pal', draggable: true, type: 'button', dataset: { type: d.type }, title: `${t('e.pal.add', { name: d.name })}${d.desc ? ` - ${d.desc}` : ''}`,
      onclick: () => addWidget(d),
      ondragstart: (e) => { e.dataTransfer.setData('text/x-rustbox-widget', d.type); e.dataTransfer.effectAllowed = 'copy'; },
    }, widgetIcon(d.type),
    h('span', { class: 'ptxt' }, h('b', { text: d.name })),
    h('small', { class: 'psize', text: `${d.w} × ${d.h}` }))))
  )));
}

function addWidget(def, at) {
  const p = page();
  if (!p) return;
  const grid = S.draft.grid;
  const ms = minSize(def);
  let r;
  if (at) {
    const c = clampRect({ x: at.x, y: at.y, w: Math.max(1, def.w), h: Math.max(1, def.h) }, grid);
    if (c.w >= ms.w && c.h >= ms.h && canPlace(p, grid, c)) r = c;
  }
  r = r ?? findFreeSlot(p, grid, Math.max(1, def.w), Math.max(1, def.h), ms.w, ms.h);
  if (!r) return toast(t('e.no_space'), 'bad');
  const w = { id: nextId('w', p.widgets.map((x) => x.id)), type: def.type, ...r, options: defaultOptions(def) };
  setPreview(false);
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

function duplicateSelected() {
  const p = page(), w = sel();
  if (!p || !w) return;
  const slot = findFreeSlot(p, S.draft.grid, w.w, w.h, w.w, w.h);
  if (!slot) return toast(t('e.no_space'), 'bad');
  const copy = { ...clone(w), ...slot, id: nextId('w', p.widgets.map(item => item.id)) };
  p.widgets.push(copy);
  S.selId = copy.id;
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
  $('#page-title').textContent = p?.title || p?.id || '';
  $('#grid-size').textContent = `${grid.cols} × ${grid.rows}`;
  cv.style.setProperty('--cols', grid.cols);
  cv.style.setProperty('--rows', grid.rows);
  if (!live.on) cv.style.aspectRatio = `${grid.cols} / ${grid.rows}`;
  cv.replaceChildren();
  for (const w of p?.widgets ?? []) {
    const el = h('button', { type: 'button', 'aria-label': widgetName(w), class: `cw ${w.id === S.selId ? 'sel' : ''}`, dataset: { id: w.id, type: w.type } },
      h('span', { class: 'box' }, h('span', { class: 'grid-icon', 'aria-hidden': 'true', text: defOf(w.type)?.icon || '▫' }), h('b', { text: widgetName(w) }), h('small', { text: `${w.w}x${w.h} @ ${w.x},${w.y}` }),
        h('span', { class: 'handle', dataset: { handle: '1' } })));
    placeStyle(el, w, grid);
    cv.append(el);
  }
}

/** Size may not shrink below the widget type's minimum (already-smaller widgets may still grow). */
function okMin(cand, w, ms) {
  return (cand.w >= ms.w || cand.w >= w.w) && (cand.h >= ms.h || cand.h >= w.h);
}

function cellAt(cv, ev) {
  const r = cv.getBoundingClientRect();
  const { cols, rows } = S.draft.grid;
  return {
    x: Math.min(cols - 1, Math.max(0, Math.floor(((ev.clientX - r.left) / r.width) * cols))),
    y: Math.min(rows - 1, Math.max(0, Math.floor(((ev.clientY - r.top) / r.height) * rows))),
  };
}

function setPreview(on) {
  if (on) setGrid(false);
  $('#center').classList.toggle('viewing', on);
  $('#btn-preview').setAttribute('aria-pressed', String(on));
  $('#canvas').hidden = on;
  renderPreview();
}

function setGrid(on) {
  $('#center').classList.toggle('schematic', on);
  $('#btn-grid').setAttribute('aria-pressed', String(on));
  if (on) setPreview(false);
}
function inspect(id) {
  setPreview(false);
  S.selId = id;
  renderCanvas();
  renderWidgetPanel();
  $('#canvas').focus({ preventScroll: true });
}
function setupCanvas() {
  const cv = $('#canvas');
  cv.addEventListener('click', (e) => {
    const tile = e.target.closest('.cw');
    if (tile && e.detail === 0) inspect(tile.dataset.id);
  });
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
    const ms = minSize(defOf(w.type));
    let moved = false;
    el.classList.add('dragging');
    el.setPointerCapture(ev.pointerId);
    const onMove = (e) => {
      const dx = Math.round((e.clientX - start.px) / cw), dy = Math.round((e.clientY - start.py) / ch);
      const cand = resize
        ? {
          x: start.x, y: start.y,
          w: Math.min(Math.max(ms.w, start.w + dx), grid.cols - start.x),
          h: Math.min(Math.max(ms.h, start.h + dy), grid.rows - start.y),
        }
        : clampRect({ x: start.x + dx, y: start.y + dy, w: start.w, h: start.h }, grid);
      if (cand.x === w.x && cand.y === w.y && cand.w === w.w && cand.h === w.h) { el.classList.remove('blocked'); return; }
      if (okMin(cand, w, ms) && canPlace(page(), grid, cand, w.id)) {
        Object.assign(w, cand);
        el.classList.remove('blocked');
        placeStyle(el, w, grid);
        el.querySelector('small').textContent = `${w.w}x${w.h} @ ${w.x},${w.y}`;
        moved = true;
        refreshDraft();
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
    if (e.key === 'Escape') { inspect(null); return; }
    const w = sel();
    if (!w || (e.target !== cv && e.target.dataset.id !== w.id)) return;
    if (e.key === 'Delete' || e.key === 'Backspace') { e.preventDefault(); deleteSelected(); return; }
    const d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (!d) return;
    e.preventDefault();
    const cand = e.shiftKey ? { x: w.x, y: w.y, w: w.w + d[0], h: w.h + d[1] } : { x: w.x + d[0], y: w.y + d[1], w: w.w, h: w.h };
    if (okMin(cand, w, minSize(defOf(w.type))) && canPlace(page(), S.draft.grid, cand, w.id)) {
      Object.assign(w, cand); changed(); renderCanvas(); renderWidgetPanel(); cv.focus();
    }
  });
}

// ---------------------------------------------------------------- right panels
function field(label, ...kids) {
  return h('div', { class: 'field' }, h('label', { text: label }), h('div', { class: 'row' }, ...kids));
}

// ---------------------------------------------------------------- widget modules, secrets, feeds
/** Import every preview module listed by the generated /editor/widgets/index.json. */
async function loadWidgetModules() {
  let urls = [];
  try { urls = await api('GET', '/editor/widgets/index.json'); } catch (e) { console.error('widget index', e); }
  await Promise.all(urls.map((u) => import(u).catch((e) => console.error(`widget module ${u}`, e))));
}

async function refreshSecrets() {
  try {
    S.secrets = (await api('GET', '/api/secrets')).keys ?? [];
    S.secretsOk = true;
  } catch (e) {
    S.secrets = [];
    S.secretsOk = false;
  }
}

async function pollFeeds() {
  const w = sel();
  if (!w || !resolveFeedIds(defOf(w.type), w.options).length) return;
  try {
    const list = await api('GET', '/api/feeds');
    S.feedInfo = Object.fromEntries((list ?? []).map((f) => [f.id, f]));
    renderFeedStatus();
  } catch { /* agent offline: status stays as is */ }
}

const isSaved = (w) => !!S.server?.pages.some((p) => p.id === S.pageId && p.widgets.some((x) => x.id === w.id));

/** Per-widget feed status (ok / error / waiting) shown in the options panel footer. */
function renderFeedStatus() {
  const box = $('#wfeeds');
  const w = sel();
  if (!box || !w) return;
  const ids = resolveFeedIds(defOf(w.type), w.options);
  if (!ids.length) { box.replaceChildren(); return; }
  box.replaceChildren(h('div', { class: 'ftitle', text: t('e.feeds') }), ...ids.map((id) => {
    const live = S.live.feeds[id];
    const info = S.feedInfo[id];
    let state = 'waiting', note = isSaved(w) ? t('e.feed.waiting') : t('e.feed.save_first');
    if (live) {
      state = live.ok ? 'ok' : 'error';
      note = live.ok ? `rev ${live.rev}, ${new Date(live.t).toLocaleTimeString()}` : live.error || 'feed error';
    } else if (info && info.ok === false && info.error) { state = 'error'; note = info.error; }
    return h('div', { class: 'feed', dataset: { feed: id, state } },
      h('i', { class: `dot ${state === 'ok' ? 'ok' : state === 'error' ? 'bad' : 'warn'}` }),
      h('code', { text: id }), h('span', { class: 'muted', text: ` ${state} - ${note}` }));
  }));
}

const humanize = (k) => k.replace(/_/g, ' ').replace(/^./, (c) => c.toUpperCase());

function listControl(cur, set, od) {
  let items = Array.isArray(cur) ? cur.filter((x) => typeof x === 'string') : [];
  const box = h('div', { class: 'list', dataset: { opt: od.key } });
  const commit = () => set([...items]);
  const draw = () => {
    box.replaceChildren(...items.map((v, i) => h('div', { class: 'list-row' },
      h('input', { type: 'text', value: v, 'aria-label': `${od.key} item ${i + 1}`, oninput: (e) => { items[i] = e.target.value; commit(); } }),
      h('button', { class: 'btn icon', type: 'button', text: '\u25b2', title: t('e.page.up'), disabled: i === 0, onclick: () => { [items[i - 1], items[i]] = [items[i], items[i - 1]]; commit(); draw(); } }),
      h('button', { class: 'btn icon', type: 'button', text: '\u25bc', title: t('e.page.down'), disabled: i === items.length - 1, onclick: () => { [items[i + 1], items[i]] = [items[i], items[i + 1]]; commit(); draw(); } }),
      h('button', { class: 'btn icon', type: 'button', text: '\u2715', title: t('e.opt.remove'), onclick: () => { items.splice(i, 1); commit(); draw(); } }))),
    h('button', { class: 'btn small', type: 'button', text: t('e.opt.add_item'), onclick: () => { items.push(''); commit(); draw(); box.querySelector('.list-row:last-of-type input')?.focus(); } }));
  };
  draw();
  return box;
}

/** City search. The chosen match is stored as `<label>@<lat>,<lon>` (see protocol::place); text that
 *  was only typed stays a plain name, which the agent looks up. */
function placeControl(cur, set, od) {
  const ru = currentLang() === 'ru';
  const note = h('small', { class: 'help' });
  const list = h('div', { class: 'places', role: 'listbox', hidden: true });
  const input = h('input', { type: 'text', value: placeLabel(cur), dataset: { opt: od.key }, spellcheck: false, autocomplete: 'off',
    placeholder: ru ? 'Начните вводить город' : 'Start typing a city', role: 'combobox', 'aria-expanded': 'false', 'aria-label': labelText(od.label) || od.label });
  let value = cur || '', found = [], active = -1, timer = 0, asked = 0;
  const tell = () => {
    const at = value.lastIndexOf('@');
    note.textContent = !value ? (ru ? 'Город не выбран' : 'No city chosen')
      : placeLabel(value) !== value ? `${ru ? 'Выбрано' : 'Chosen'}: ${value.slice(at + 1).replace(',', ', ')}`
        : ru ? 'Лучше выбрать город из списка: одинаковых названий бывает несколько' : 'Better pick the city from the list: names can repeat';
  };
  const close = () => { list.hidden = true; active = -1; input.setAttribute('aria-expanded', 'false'); };
  const mark = (i) => {
    active = i;
    [...list.children].forEach((el, k) => el.setAttribute('aria-selected', String(k === i)));
    list.children[i]?.scrollIntoView({ block: 'nearest' });
  };
  const choose = (p) => {
    value = placeValue(p);
    input.value = placeLabel(value);
    set(value); tell(); close();
  };
  const show = (nodes) => { list.replaceChildren(...nodes); list.hidden = false; input.setAttribute('aria-expanded', 'true'); };
  const search = async () => {
    const q = input.value.trim(), mine = ++asked;
    if (q.length < 2) return close();
    try {
      const hits = await api('GET', `/api/places?q=${encodeURIComponent(q)}&lang=${currentLang()}`);
      if (mine !== asked) return; // a newer search is on its way
      found = hits; active = -1;
      if (!found.length) return show([h('p', { class: 'hint', text: ru ? 'Ничего не найдено' : 'Nothing found' })]);
      // mousedown comes before the field loses the focus
      show(found.map((p) => h('button', { type: 'button', class: 'place', role: 'option', tabIndex: -1, onmousedown: (e) => { e.preventDefault(); choose(p); } },
        h('b', { text: p.name }), h('small', { text: [p.region, p.country].filter(Boolean).join(', ') }))));
    } catch (e) {
      if (mine === asked) show([h('p', { class: 'hint', text: `${ru ? 'Поиск не удался' : 'The search failed'}: ${e.message}` })]);
    }
  };
  input.addEventListener('input', () => {
    value = input.value.trim();
    set(value); tell();
    clearTimeout(timer);
    timer = setTimeout(search, 300);
  });
  input.addEventListener('keydown', (e) => {
    if (list.hidden || !found.length) return;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); mark((active + (e.key === 'ArrowDown' ? 1 : found.length - 1 + (active < 0))) % found.length); }
    else if (e.key === 'Enter') { e.preventDefault(); choose(found[Math.max(active, 0)]); }
    else if (e.key === 'Escape') { e.stopPropagation(); close(); }
  });
  input.addEventListener('blur', () => { clearTimeout(timer); asked++; close(); });
  tell();
  return h('div', { class: 'placebox' }, input, list, note);
}

/** `secret` option: dropdown of existing names + inline "New secret..." form. Values never come back. */
function secretControl(cur, set, od, redraw) {
  const wrap = h('div', { class: 'secret', dataset: { opt: od.key } });
  if (!S.secretsOk) {
    wrap.append(h('p', { class: 'hint', text: t('e.opt.secret_local') }));
    return wrap;
  }
  const names = [...S.secrets];
  if (cur && !names.includes(cur)) names.push(cur);
  const select = h('select', { 'aria-label': od.key, onchange: (e) => {
    if (e.target.value === '__new__') { form.hidden = false; form.querySelector('input').focus(); return; }
    form.hidden = true; set(e.target.value); redraw();
  } },
  h('option', { value: '', text: t('e.none'), selected: !cur }),
  names.map((n) => h('option', { value: n, text: S.secrets.includes(n) ? n : t('e.opt.missing', { name: n }), selected: n === cur })),
  h('option', { value: '__new__', text: t('e.opt.new_secret') }));
  const del = cur && S.secrets.includes(cur) ? h('button', {
    class: 'btn small danger', type: 'button', text: t('e.delete'), title: t('e.opt.secret_deleted', { name: cur }),
    onclick: async (e) => {
      const b = e.currentTarget;
      if (!b.classList.contains('confirm')) { b.classList.add('confirm'); b.textContent = t('e.sure'); setTimeout(() => { b.classList.remove('confirm'); b.textContent = t('e.delete'); }, 2500); return; }
      try { await api('PUT', '/api/secrets', { name: cur, value: null }); await refreshSecrets(); set(''); toast(t('e.opt.secret_deleted', { name: cur }), 'ok'); redraw(); } catch (err) { toast(err.message, 'bad'); }
    },
  }) : null;
  const nameIn = h('input', { type: 'text', placeholder: t('e.opt.secret_name'), 'aria-label': t('e.sec.name'), autocomplete: 'off', maxLength: 64 });
  const valIn = h('input', { type: 'password', placeholder: t('e.opt.secret_value'), 'aria-label': t('e.sec.value'), autocomplete: 'new-password' });
  const form = h('div', { class: 'secret-form', hidden: true },
    nameIn, valIn,
    h('div', { class: 'row' },
      h('button', { class: 'btn small primary', type: 'button', text: t('e.opt.secret_save'), onclick: async () => {
        const name = nameIn.value.trim();
        if (!/^[A-Za-z0-9_.-]{1,64}$/.test(name)) return toast(t('e.opt.secret_bad_name'), 'bad');
        if (!valIn.value) return toast(t('e.opt.secret_no_value'), 'bad');
        try {
          await api('PUT', '/api/secrets', { name, value: valIn.value });
          valIn.value = ''; // never kept in the page
          await refreshSecrets();
          set(name); toast(t('e.opt.secret_saved', { name }), 'ok'); redraw();
        } catch (e) { valIn.value = ''; toast(e.message, 'bad'); }
      } }),
      h('button', { class: 'btn small', type: 'button', text: t('e.cancel'), onclick: () => { valIn.value = ''; form.hidden = true; select.value = cur || ''; } })));
  wrap.append(h('div', { class: 'row' }, select, del), form);
  return wrap;
}

/** Name of a choice of an `enum` / `multi` option. */
function choiceName(type, key, value) {
  return choiceText(type, key, value) ?? (value === 'rings' ? 'PhoneBox rings' : value);
}

/** An error of checkOption for people. */
function optionError(e) {
  if (!e || currentLang() !== 'ru') return e;
  const limit = /^expected a number (>=|<=) (.+)$/.exec(e);
  if (limit) return `Нужно число ${limit[1] === '>=' ? 'не меньше' : 'не больше'} ${limit[2]}`;
  return e === 'expected a number' ? 'Нужно число' : e;
}

function updateMonitorChoices() {
  const list = $('#brightness-monitors');
  if (!list) return;
  const ru = currentLang() === 'ru';
  const monitors = S.live.feeds['audio-brightness']?.data?.monitors || [];
  list.replaceChildren(h('option', { value: '', label: ru ? 'Все экраны' : 'All displays' }),
    ...monitors.map(m => h('option', {
      value: m.id, label: m.id === 'panel' && ru ? 'Встроенный экран' : m.name
    })));
}
function optionControl(w, def, od, cur, set, redraw) {
  const k = od.key;
  if (w.type === 'brightness' && k === 'device') {
    const input = h('input', { type: 'text', value: cur || '',
      placeholder: currentLang() === 'ru' ? 'Все экраны' : 'All displays',
      'aria-label': od.label, oninput: e => set(e.target.value) });
    input.setAttribute('list', 'brightness-monitors');
    const datalist = h('datalist', { id: 'brightness-monitors' });
    queueMicrotask(updateMonitorChoices);
    return h('div', {}, input, datalist);
  }
  switch (od.kind) {
    case 'enum':
      return h('select', { dataset: { opt: k }, onchange: (e) => set(e.target.value) },
        od.values.map((v) => h('option', { value: v, text: choiceName(w.type, k, v), selected: v === cur })));
    case 'bool':
      return h('input', { type: 'checkbox', checked: !!cur, dataset: { opt: k }, onchange: (e) => set(e.target.checked) });
    case 'multi': {
      const chosen = new Set(Array.isArray(cur) ? cur : []);
      return h('div', { class: 'multi', dataset: { opt: k } }, od.values.map((v) => h('label', {},
        h('input', { type: 'checkbox', checked: chosen.has(v), value: v,
          onchange: (e) => { if (e.target.checked) chosen.add(v); else chosen.delete(v); set(od.values.filter((x) => chosen.has(x))); } }), choiceName(w.type, k, v))));
    }
    case 'number':
      return h('input', { type: 'number', value: cur ?? '', min: od.min ?? undefined, max: od.max ?? undefined, step: od.step ?? 'any', dataset: { opt: k },
        oninput: (e) => set(e.target.value === '' ? NaN : Number(e.target.value)) });
    case 'text':
      return h('textarea', { rows: 4, value: cur ?? '', dataset: { opt: k }, oninput: (e) => set(e.target.value) });
    case 'color': {
      const hex = /^#[0-9a-fA-F]{6}$/;
      const color = h('input', { type: 'color', value: hex.test(cur) ? cur : '#000000', dataset: { opt: k } });
      const text = h('input', { type: 'text', value: cur ?? '', placeholder: '#rrggbb', maxLength: 9, 'aria-label': `${k} hex` });
      color.addEventListener('input', () => { text.value = color.value; set(color.value); });
      text.addEventListener('input', () => { if (hex.test(text.value)) color.value = text.value; set(text.value); });
      return h('div', { class: 'row' }, color, text);
    }
    case 'secret': return secretControl(cur, set, od, redraw);
    case 'place': return placeControl(cur, set, od);
    case 'list': return listControl(cur, set, od);
    case 'time':
      return h('input', { type: 'time', value: cur ?? '', dataset: { opt: k }, onchange: (e) => set(e.target.value) });
    case 'page':
      return h('select', { dataset: { opt: k }, onchange: (e) => set(e.target.value) },
        h('option', { value: '', text: '(none)', selected: !cur }),
        S.draft.pages.map((p) => h('option', { value: p.id, text: `${p.title || p.id} (${p.id})`, selected: p.id === cur })));
    case 'url':
      return h('input', { type: 'text', inputmode: 'url', placeholder: 'https://', value: cur ?? '', dataset: { opt: k }, oninput: (e) => set(e.target.value) });
    case 'string':
      return h('input', { type: 'text', value: cur ?? '', dataset: { opt: k }, oninput: (e) => set(e.target.value) });
    default: {
      const custom = optionControlFor(od.kind);
      if (custom) return custom({ h, od, cur, set, redraw, pages: S.draft.pages, defs: S.defs, widget: w, optionRows, nameOf: (type) => widgetName({ type }), iconOf: widgetIcon });
      return h('p', { class: 'hint', text: t('e.widget.unsupported') });
    }
  }
}

function splitQuotaWidget(w) {
  const p = page();
  const providers = w.options?.providers ?? ['claude', 'codex'];
  if (providers.length !== 2 || !providers.includes('claude') || !providers.includes('codex')) return;
  const size = [4, 2].find(n => (w.w >= 2 * n && w.h >= n) || (w.h >= 2 * n && w.w >= n));
  if (!size) return toast(t('e.no_space'), 'bad');
  const horizontal = w.w >= 2 * size;
  const ids = p.widgets.map(item => item.id);
  const widgets = providers.map((provider, i) => {
    const type = provider + '-quota';
    const options = defaultOptions(defOf(type));
    if (provider === 'codex') options.sessionDetails = w.options.sessionDetails ?? true;
    return {
      id: i === 0 ? w.id : nextId('w', ids), type,
      x: w.x + (horizontal ? size * i : 0), y: w.y + (horizontal ? 0 : size * i),
      w: size, h: size, options,
    };
  });
  const index = p.widgets.indexOf(w);
  p.widgets.splice(index, 1, ...widgets);
  S.selId = widgets[0].id;
  changed(); renderAll();
}

/** The settings of a widget (`{ type, options }`, also one inside a stack) as form rows.
 *  `changed` runs after every accepted change, `redraw` rebuilds the form. `id` prefixes the ids. */
function optionRows(w, def, changedHere, redraw, id = 'opt') {
  const rows = [];
  const refreshWhen = () => { for (const r of rows) r.el.hidden = !optionVisible(def, r.od, w.options); };
  for (const od of def.options) {
    const cur = w.options?.[od.key] ?? od.default;
    const err = h('small', { class: 'err', hidden: true });
    const showErr = (e) => { err.textContent = optionError(e) ?? ''; err.hidden = !e; };
    const set = (v) => {
      const e = checkOption(od, v);
      showErr(e);
      if (e) return false;
      w.options = w.options || {};
      w.options[od.key] = v;
      changedHere(); refreshWhen();
      return true;
    };
    const ctl = optionControl(w, def, od, cur, set, redraw);
    const label = labelText(od.label) || od.label || humanize(od.key);
    const control = ctl.matches('input,select,textarea') ? ctl : ctl.querySelector('.placebox > input') || null;
    if (control) control.id = `${id}-${od.key}`;
    const help = hintText(od.help) ?? od.help;
    const row = h('div', { class: 'field opt', dataset: { optrow: od.key } },
      h('label', { text: label, htmlFor: control?.id }),
      h('div', { class: 'ctl' }, ctl, help ? h('small', { class: 'help', text: help }) : null, err));
    showErr(w.options && od.key in w.options ? checkOption(od, w.options[od.key]) : null);
    rows.push({ od, el: row });
  }
  refreshWhen();
  return rows.map((r) => r.el);
}

function renderWidgetPanel() {
  const panel = $('#widget-panel');
  const w = sel();
  panel.replaceChildren(h('h2', {}, w ? t('e.inspect') : t('e.pal.title'),
    w ? h('button', { class: 'btn icon', text: '×', title: t('e.close'), onclick: () => inspect(null) }) : null));
  S.wdata = null;
  if (!w) {
    panel.append(h('p', { class: 'hint', text: t('e.widget.select') }));
    const items = [...(page()?.widgets || [])].sort((a, b) => a.y - b.y || a.x - b.x);
    for (const item of items) panel.append(h('button', { class: 'layer', dataset: { type: item.type }, onclick: () => inspect(item.id) },
      widgetIcon(item.type), h('span', { text: widgetName(item) }),
      h('small', { text: `${item.w} × ${item.h}` })));
    return;
  }
  panel.append(h('div', { class: 'widget-title' }, h('b', { text: widgetName(w), title: w.id }),
    h('button', { class: 'btn small', id: 'btn-dup-widget', text: currentLang() === 'ru' ? 'Копия' : 'Duplicate', onclick: duplicateSelected }),
    h('button', { class: 'btn small danger', id: 'btn-del-widget', text: t('e.delete'), onclick: deleteSelected })));
  const def = defOf(w.type);
  const ru = currentLang() === 'ru';
  const singleQuota = ['codex-quota', 'claude-quota'].includes(w.type);
  const quotaWidget = singleQuota || ['quotas', 'codexbar'].includes(w.type);
  const desc = ru && (singleQuota || ['quotas', 'codexbar'].includes(w.type)) ? 'Дуги показывают остаток на 5 часов и неделю. Белая метка показывает, сколько времени осталось до сброса.'
    : widgetDesc(def);
  if (desc) panel.append(h('p', { class: 'hint', text: desc }));
  const ms = minSize(def);
  const rect = h('div', { class: 'rect' });
  for (const k of ['x', 'y', 'w', 'h']) {
    const input = h('input', { type: 'number', value: w[k], min: k === 'w' ? ms.w : k === 'h' ? ms.h : 0, dataset: { rect: k }, 'aria-label': k });
    input.addEventListener('change', () => {
      const cand = { x: w.x, y: w.y, w: w.w, h: w.h, [k]: Number(input.value) };
      if (!okMin(cand, w, ms)) { input.value = w[k]; toast(t('e.widget.min_size', { name: def?.name ?? w.type, w: ms.w, h: ms.h }), 'bad'); }
      else if (canPlace(page(), S.draft.grid, cand, w.id)) { Object.assign(w, cand); changed(); renderCanvas(); }
      else { input.value = w[k]; toast(t('e.widget.blocked'), 'bad'); }
    });
    rect.append(h('div', {}, h('label', { text: k.toUpperCase() }), input));
  }
  panel.append(rect);
  if (quotaWidget) {
    const resize = size => {
      const candidate = { ...w, w: size, h: size };
      if (!canPlace(page(), S.draft.grid, candidate, w.id)) return toast(t('e.no_space'), 'bad');
      Object.assign(w, candidate); changed(); renderAll();
    };
    panel.append(h('div', { class: 'row wrap' },
      h('button', { class: 'btn small', text: '2 × 2', disabled: w.w === 2 && w.h === 2, onclick: () => resize(2) }),
      h('button', { class: 'btn small', text: '4 × 4', disabled: w.w === 4 && w.h === 4, onclick: () => resize(4) })));
    if (!singleQuota && w.w <= 2 && w.h <= 2 && (w.options?.providers?.length ?? 2) > 1) {
      panel.append(h('p', { class: 'hint', text: ru
        ? 'В размере 2×2 показывается один сервис за раз. Включите чередование или выберите один сервис.'
        : 'A 2×2 tile shows one provider at a time. Enable rotation or choose one provider.' }));
    }
  }
  if (['quotas', 'codexbar'].includes(w.type) && defOf('codex-quota') && defOf('claude-quota')) {
    const providers = w.options?.providers ?? ['claude', 'codex'];
    if (providers.length === 2 && providers.includes('claude') && providers.includes('codex')) {
      panel.append(h('button', { class: 'btn small', id: 'split-quotas',
        text: ru ? 'Разделить Codex и Claude' : 'Separate Codex and Claude',
        onclick: () => splitQuotaWidget(w) }));
    }
  }
  if (!def) { panel.append(h('p', { class: 'hint', text: t('e.widget.no_def') })); return; }
  if (!def.options.length) panel.append(h('p', { class: 'hint', text: t('e.widget.no_options') }));

  panel.append(...optionRows(w, def, () => { changed(); renderFeedStatus(); }, renderWidgetPanel));

  panel.append(h('div', { id: 'wfeeds', class: 'wfeeds' }));
  renderFeedStatus();
  if (def.feeds?.length) pollFeeds();
  if (def.actions?.length) panel.append(actionsBox(w, def));
  if (DEV || !def.options.length) panel.append(dataBox(w));
}

function actionsBox(w, def) {
  const out = h('pre', { class: 'result', id: 'action-result', hidden: true });
  const saved = isSaved(w);
  return h('div', { class: 'actions' }, h('div', { class: 'ftitle', text: t('e.actions') }),
    h('div', { class: 'row wrap' }, def.actions.map((a) => h('button', {
      class: 'btn small', type: 'button', text: t('e.action.test', { name: a }), disabled: !saved, dataset: { action: a },
      title: saved ? '' : t('e.action.save_first'),
      onclick: async () => {
        out.hidden = false; out.className = 'result'; out.textContent = '...';
        try {
          const r = await api('POST', '/api/action', { page: S.pageId, widget: w.id, action: a, args: {} });
          out.textContent = JSON.stringify(r, null, 2);
        } catch (e) { out.className = 'result bad'; out.textContent = `HTTP ${e.status ?? '?'}: ${e.message}`; }
      },
    }))), saved ? null : h('p', { class: 'hint', text: t('e.action.save_first') }), out);
}

/** Generic JSON viewer/editor for GET/PUT /api/widget-data/<page>/<widget> (collapsed by default). */
function dataBox(w) {
  const page = S.pageId;
  const ta = h('textarea', { rows: 6, spellcheck: false, id: 'wdata-text', class: 'mono' });
  const msg = h('small', { class: 'err', hidden: true });
  let dirty = false;
  const url = `/api/widget-data/${encodeURIComponent(page)}/${encodeURIComponent(w.id)}`;
  const load = async () => {
    try {
      const d = await api('GET', url);
      ta.value = JSON.stringify(d ?? {}, null, 2); dirty = false; msg.hidden = true;
    } catch (e) { msg.hidden = false; msg.textContent = e.message; }
  };
  ta.addEventListener('input', () => { dirty = true; });
  const box = h('details', { class: 'wdata', id: 'wdata', ontoggle: (e) => {
    if (e.target.open) { S.wdata = { page, widget: w.id, rev: 0, isDirty: () => dirty, set: (d) => { ta.value = JSON.stringify(d, null, 2); } }; load(); } else S.wdata = null;
  } },
  h('summary', { text: t('e.data.title') }), ta,
  h('div', { class: 'row' },
    h('button', { class: 'btn small primary', type: 'button', text: t('e.data.save'), onclick: async () => {
      let v;
      try { v = JSON.parse(ta.value || '{}'); } catch (e) { msg.hidden = false; msg.textContent = `Invalid JSON: ${e.message}`; return; }
      try { await api('PUT', url, v); dirty = false; msg.hidden = true; toast(t('e.data.saved'), 'ok'); } catch (e) { msg.hidden = false; msg.textContent = e.message; }
    } }),
    h('button', { class: 'btn small', type: 'button', text: t('e.data.reload'), onclick: load })), msg);
  return box;
}

function onWidgetData(ev) {
  live.document(ev);
  const d = S.wdata;
  if (!d || d.page !== ev.page || d.widget !== ev.widget || d.isDirty()) return;
  d.set(ev.data);
}

const HEX = /^#[0-9a-fA-F]{6}$/;

/** Per-page look: own accent and tint (empty = the theme's). */
function renderPageLookPanel() {
  const panel = $('#page-look-panel');
  const p = page();
  const ru = currentLang() === 'ru';
  panel.replaceChildren(h('h2', { text: ru ? 'Страница' : 'Page' }));
  if (!p) return;
  const updatePage = () => { changed(); renderPages(); };
  const toggle = (key, text, checked) => h('label', { class: 'check' },
    h('input', { type: 'checkbox', checked, dataset: { pageOption: key },
      onchange: e => { p[key] = e.target.checked; updatePage(); renderPageLookPanel(); } }), text);
  const idle = h('input', { type: 'number', min: 0, max: 3600, step: 1, value: p.idle_sec ?? '',
    placeholder: String(S.draft.display?.idle_return_sec ?? 90), dataset: { pageOption: 'idle_sec' },
    'aria-label': ru ? 'Возврат домой, секунд' : 'Return home, seconds',
    onchange: e => {
      const n = e.target.value === '' ? null : e.target.valueAsNumber;
      if (n !== null && (!Number.isInteger(n) || n < 0 || n > 3600)) {
        e.target.value = p.idle_sec ?? '';
        return;
      }
      p.idle_sec = n;
      changed();
    } });
  panel.append(field(ru ? 'Значок' : 'Icon', h('input', { type: 'text', value: p.icon || '', maxLength: 32,
    dataset: { pageOption: 'icon' }, 'aria-label': ru ? 'Значок страницы' : 'Page icon',
    onchange: e => { p.icon = [...e.target.value].slice(0, 16).join(''); updatePage(); } })),
    toggle('enabled', ru ? 'Показывать на телефоне' : 'Shown on the phone', p.enabled !== false),
    toggle('sub_page', ru ? 'Подстраница (открывается по кнопке)' : 'Subpage (opens from a key)', p.sub_page === true),
    field(ru ? 'Возврат домой, с' : 'Return home, s', idle),
    h('p', { class: 'hint', text: ru ? '0 — оставаться здесь. Пусто — общая настройка.' : '0 stays on this page. Blank uses the global setting.' }),
    h('button', { class: 'btn small', id: 'page-home', text: ru ? 'Сделать домашней' : 'Make home page',
      disabled: p.enabled === false || p.sub_page === true || S.draft.display?.home_page === p.id,
      onclick: () => {
        S.draft.display ??= { idle_return_sec: 90, ring_pages: false, home_page: '' };
        S.draft.display.home_page = p.id; updatePage(); renderPageLookPanel();
      } }),
    h('h2', { text: t('e.page.look'), style: 'margin-top:18px' }));
  panel.append(h('p', { class: 'hint', text: t('e.page.look_hint') }));
  const update = () => {
    $('#page-look-reset').disabled = !p.accent && !p.tint;
    changed();
  };
  for (const [key, label] of [['accent', 'e.page.accent'], ['tint', 'e.page.tint']]) {
    const base = S.draft.theme[key];
    const color = h('input', { type: 'color', value: HEX.test(p[key]) ? p[key] : HEX.test(base) ? base : '#000000', dataset: { pageLook: key } });
    const text = h('input', { type: 'text', value: p[key] ?? '', maxLength: 7, placeholder: base, 'aria-label': t(label) });
    color.addEventListener('input', () => { p[key] = color.value; text.value = color.value; update(); });
    text.addEventListener('input', () => {
      if (HEX.test(text.value)) { p[key] = text.value; color.value = text.value; update(); }
      else if (text.value === '') { p[key] = ''; color.value = base; update(); }
    });
    panel.append(field(t(label), color, text));
  }
  panel.append(h('button', { class: 'btn small', id: 'page-look-reset', type: 'button', text: t('e.page.reset'),
    disabled: !p.accent && !p.tint, onclick: () => { p.accent = ''; p.tint = ''; changed(); renderPageLookPanel(); } }));
}

// ---------------------------------------------------------------- preview + change tracking
function renderPreview() {
  if (!S.draft) return;
  if (live.on) { live.update(S.draft, S.pageId, $('#canvas').hidden); return; }
  $('#canvas-wrap').style.setProperty('--gap', `${S.draft.theme.gap}px`);
  $('#canvas-wrap').style.setProperty('--radius', `${S.draft.theme.radius}px`);
  renderPage($('#preview'), S.draft, page(), {
    state: S.live.state, history: S.live.history, feeds: S.live.feeds, defOf, resolveFeedIds,
  });
}

// Keep one checkpoint per completed drag. Text inputs keep their native undo.
const undoStack = [], redoStack = [];
let lastDraft = null;
let lastInput = null;
function changed() {
  if (!sameConfig(lastDraft, S.draft)) {
    const input = document.activeElement?.matches('textarea, input:is([type=text],[type=number],[type=color],[type=range])') ? document.activeElement : null;
    if (!input || input !== lastInput || !undoStack.length) {
      undoStack.push({ draft: lastDraft, pageId: S.pageId, selId: S.selId });
      if (undoStack.length > 50) undoStack.shift();
    }
    lastInput = input;
    redoStack.length = 0;
    lastDraft = clone(S.draft);
  }
  refreshDraft();
}
function restore(from, to) {
  if (!from.length || S.saving) return;
  to.push({ draft: lastDraft, pageId: S.pageId, selId: S.selId });
  const { draft, pageId, selId } = from.pop();
  lastInput = null;
  lastDraft = draft;
  const languageChanged = S.draft.theme.lang !== draft.theme.lang;
  S.draft = clone(draft);
  S.draft.config_rev = S.server.config_rev;
  S.pageId = pageId;
  S.selId = selId;
  if (!sel()) S.selId = null;
  S.serverErrors = [];
  if (languageChanged) applyLang();
  renderAll();
}
let rafPending = false;
/** Draft changed: refresh header (dirty flag) and preview, coalesced per frame. */
function refreshDraft() {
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
  renderWidgetPanel(); renderPageLookPanel(); renderPreview();
}

function adopt(cfg) {
  S.server = clone(cfg);
  S.draft = clone(cfg);
  lastDraft = clone(cfg);
  undoStack.length = redoStack.length = 0;
  lastInput = null;
  S.externalCfg = null;
  if (!page()) S.pageId = S.draft.pages[0]?.id ?? null;
  if (!sel()) S.selId = null;
  renderAll();
  loadLang(S.draft.theme?.lang ?? 'auto').then(() => { renderAll(); refreshSettings(); });
}

async function save() {
  if (!S.draft || S.saving || !isDirty()) return;
  const sent = clone(S.draft);
  S.serverErrors = [];
  const local = validate(S.draft, S.defs);
  if (local.length) { S.serverErrors = local; renderBanner(); return; }
  S.saving = true; renderHeader();
  try {
    let cfg = await api('PUT', '/api/config', S.draft);
    if (!cfg || !Array.isArray(cfg.pages)) cfg = await api('GET', '/api/config');
    if (sameConfig(sent, S.draft)) {
      adopt(cfg);
    } else {
      // Keep edits made while the request was in flight.
      S.server = clone(cfg);
      S.draft.config_rev = cfg.config_rev;
      if (S.externalCfg?.config_rev <= cfg.config_rev) S.externalCfg = null;
      renderBanner();
    }
    toast(t('e.saved'), 'ok');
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
    live.state(st);
    if (L.history.length > 60) L.history.shift();
    renderHeader(); renderPreview();
  });
  es.addEventListener('feed', (e) => { L.lastEvent = Date.now(); onFeed(JSON.parse(e.data)); });
  es.addEventListener('widget_data', (e) => onWidgetData(JSON.parse(e.data)));
  es.addEventListener('config', (e) => {
    const cfg = JSON.parse(e.data);
    if (!S.server || cfg.config_rev <= S.server.config_rev) return;
    if (S.saving || isDirty()) { S.externalCfg = cfg; renderBanner(); } else { adopt(cfg); toast(t('e.toast.external')); }
  });
}

async function boot() {
  $('.logo').src = $('link[rel=icon]').href;
  await loadLang('auto');
  $('#btn-preview').onclick = () => setPreview(!$('#canvas').hidden);
  $('#btn-grid').onclick = () => setGrid(!$('#center').classList.contains('schematic'));
  $('#undo').onclick = () => restore(undoStack, redoStack);
  $('#redo').onclick = () => restore(redoStack, undoStack);
  $('#btn-save').addEventListener('click', save);
  $('#btn-revert').addEventListener('click', revert);
  $('#btn-add-page').addEventListener('click', openTemplateDialog);
  $('#pair-close').addEventListener('click', closePair);
  initSettings({ S, h, api, toast, changed, renderAll, refreshSecrets, setLang: applyLang });
  $('#pair-dialog').addEventListener('cancel', (e) => { e.preventDefault(); closePair(); });
  setupCanvas();
  window.addEventListener('beforeunload', (e) => { if (isDirty()) { e.preventDefault(); e.returnValue = ''; } });
  document.addEventListener('keydown', (e) => {
    if ($('dialog[open]')) return;
    if (e.key === 'Escape' && $('#canvas').hidden) setPreview(false);
    if (!(e.ctrlKey || e.metaKey)) return;
    if (e.code === 'KeyS') { e.preventDefault(); save(); }
    if (e.target.matches('input, textarea, select, [contenteditable]')) return;
    if (e.code === 'KeyZ' || e.code === 'KeyY') {
      e.preventDefault();
      if (e.shiftKey || e.code === 'KeyY') restore(redoStack, undoStack);
      else restore(undoStack, redoStack);
    }
  });
  document.addEventListener('focusout', e => { if (lastInput === e.target) lastInput = null; });
  $('#pal-search').addEventListener('input', (e) => { S.search = e.target.value; renderPalette(); });
  setInterval(pollFeeds, 3000);
  setInterval(() => { renderHeader(); if (!S.live.state || Date.now() - S.live.lastEvent > 1500) renderPreview(); }, 1000);
  try {
    const [info, cfg, templates, defs] = await Promise.all([
      api('GET', '/api/info'), api('GET', '/api/config'), api('GET', '/api/templates'), api('GET', '/api/widgets'),
    ]);
    S.info = info; S.online = true; S.templates = templates; S.defs = defs;
    await loadLang(cfg.theme?.lang ?? 'auto');
    await loadWidgetModules();
    await refreshSecrets();
    adopt(cfg);
  } catch (e) {
    S.online = false; renderHeader();
    const b = $('#banner');
    b.className = 'banner'; b.hidden = false;
    b.textContent = t('e.err.unreachable', { msg: e.message });
    return;
  }
  connectStream();
  await openLive();
}

function onFeed(f) {
  const old = S.live.feeds[f.id];
  if (old && f.rev < old.rev) return;
  S.live.feeds[f.id] = f;
  live.feed(f);
  if (f.id === 'audio-brightness') updateMonitorChoices();
  renderPreview(); renderFeedStatus();
}

/** Show the page with the phone's own program where that is possible. */
async function openLive() {
  const on = await startLive({
    api, toast,
    viewing: () => $('#canvas').hidden,
    leave: () => setPreview(false),
    dirty: isDirty,
    feed: onFeed,
    showPage: (id) => { if (id !== S.pageId && S.draft.pages.some((p) => p.id === id)) selectPage(id); },
    radius: () => S.draft.theme.radius,
  });
  if (!on) return;
  live.pc(S.info?.pc ?? '');
  if (S.live.state) live.state(S.live.state);
  for (const f of Object.values(S.live.feeds)) live.feed(f);
  renderAll();
}

boot();
