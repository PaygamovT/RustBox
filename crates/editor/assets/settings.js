// Settings dialog: appearance (language, colours, card style, font, wallpaper), paired phones,
// Wi-Fi pairing, secrets, import / export, general. Opened from the top bar.
import { t, languages, currentLang } from '/editor/i18n.js';
import { clone, validate, pageFromTemplate } from '/editor/model.js';

let ctx = null; // { S, h, api, toast, changed, renderAll, setLang }
const HEX = /^#[0-9a-fA-F]{6}$/;
const TABS = ['look', 'phones', 'wifi', 'secrets', 'data', 'general'];
let tab = 'look';
let phoneTimer = null;
let phones = { list: [], now: 0, error: null };

export function initSettings(c) {
  ctx = c;
  const dlg = document.getElementById('settings-dialog');
  dlg.addEventListener('close', stopTimers);
  dlg.addEventListener('cancel', () => stopTimers());
  document.getElementById('btn-settings').addEventListener('click', () => openSettings());
}

export function openSettings(which) {
  if (which) tab = which;
  const dlg = document.getElementById('settings-dialog');
  render();
  if (!dlg.open) dlg.showModal();
}

/** Redraw the open dialog (language change, config adopted). */
export function refreshSettings() {
  const dlg = document.getElementById('settings-dialog');
  if (dlg?.open) render();
}

function stopTimers() {
  clearInterval(phoneTimer);
  phoneTimer = null;
  stopPair();
}

function field(label, ...kids) {
  const { h } = ctx;
  return h('div', { class: 'field' }, h('label', { text: label }), h('div', { class: 'row' }, ...kids));
}

function render() {
  const { h } = ctx;
  const dlg = document.getElementById('settings-dialog');
  stopTimers();
  const nav = h('nav', { class: 'tabs', role: 'tablist' }, TABS.map((k) => h('button', {
    class: `tab${k === tab ? ' active' : ''}`, type: 'button', role: 'tab', dataset: { tab: k },
    'aria-selected': k === tab ? 'true' : 'false', text: t(`e.set.tab.${k}`),
    onclick: () => { tab = k; render(); },
  })));
  const body = h('div', { class: 'tab-body', id: 'settings-body' });
  dlg.replaceChildren(
    h('div', { class: 'dlg-head' }, h('h3', { text: t('e.set.title') }),
      h('button', { class: 'btn', id: 'settings-close', type: 'button', text: t('e.close'), onclick: () => dlg.close() })),
    nav, body);
  ({ look, phones: phonesTab, wifi, secrets, data, general })[tab](body);
}

// ---------------------------------------------------------------- appearance
const CARD_STYLES = ['glass', 'flat', 'outline', 'classic'];
const FONTS = ['system', 'jetbrains', 'sharetech', 'vt323'];

// PhoneBox's MIT-licensed display palette, applied through RustBox's theme model.
const PRESETS = [
  { name: 'PhoneBox', bg: '#06080b', fg: '#eef2f6', accent: '#2dd4bf', tint: '#8b5cf6', card_style: 'classic' },
  { name: 'AMOLED', bg: '#000000', fg: '#eef2f6', accent: '#2dd4bf', tint: '#000000', card_style: 'classic' },
  { name: 'Midnight', bg: '#060a17', fg: '#eef2f6', accent: '#8da8ff', tint: '#7896ff', card_style: 'classic' },
  { name: 'Warm', bg: '#0e0907', fg: '#f6ede5', accent: '#ffc496', tint: '#ffc496', card_style: 'classic' },
  { name: 'Graphite', bg: '#16181c', fg: '#eef2f6', accent: '#2dd4bf', tint: '#5b6472', card_style: 'classic' },
  { name: 'White', bg: '#ffffff', fg: '#14171c', accent: '#0f9d8a', tint: '#d7dce4', card_style: 'classic' },
];

function look(body) {
  const { S, h, changed } = ctx;
  const th = S.draft.theme;
  const section = (title, ...kids) => h('section', { class: 'sub' }, h('h4', { text: title }), ...kids);

  const sel = h('select', { id: 'lang-select', 'aria-label': t('e.look.language'), onchange: async (e) => {
    th.lang = e.target.value; changed();
    await ctx.setLang(th.lang);
  } },
  h('option', { value: 'auto', text: t('e.look.auto'), selected: th.lang === 'auto' }),
  languages().map((l) => h('option', { value: l.code, text: l.name, selected: th.lang === l.code })));
  body.append(section(t('e.look.language'), field(t('e.look.language'), sel),
    h('p', { class: 'hint', text: t('e.look.language_hint') })));

  body.append(section(currentLang() === 'ru' ? 'Темы PhoneBox' : 'PhoneBox themes',
    h('div', { class: 'theme-preset-grid' }, PRESETS.map(preset =>
      h('button', { class: 'btn theme-preset', type: 'button', dataset: { preset: preset.name },
        onclick: () => {
          const { name: _name, ...colors } = preset;
          Object.assign(th, colors, { radius: 20, gap: 8, glass: true });
          changed(); render();
        } },
        h('span', { class: 'theme-swatches', style: `background:${preset.bg};color:${preset.fg};border-color:${preset.accent}` },
          h('i', { style: `background:${preset.accent}` }), 'Aa'), preset.name)))));

  const colors = [];
  for (const [key, label] of [['bg', 'e.look.bg'], ['fg', 'e.look.fg'], ['accent', 'e.look.accent'], ['tint', 'e.look.tint']]) {
    const color = h('input', { type: 'color', value: HEX.test(th[key]) ? th[key] : '#000000', dataset: { theme: key } });
    const text = h('input', { type: 'text', value: th[key], maxLength: 7, 'aria-label': t(label) });
    color.addEventListener('input', () => { th[key] = color.value; text.value = color.value; changed(); paintPreview(); });
    text.addEventListener('input', () => { if (HEX.test(text.value)) { th[key] = text.value; color.value = text.value; changed(); paintPreview(); } });
    colors.push(field(t(label), color, text));
  }
  for (const [key, label, max] of [['radius', 'e.look.radius', 40], ['gap', 'e.look.gap', 24]]) {
    const out = h('span', { text: `${th[key]}px`, style: 'width:40px;text-align:right' });
    const r = h('input', { type: 'range', min: 0, max, value: th[key], dataset: { theme: key } });
    r.addEventListener('input', () => { th[key] = Number(r.value); out.textContent = `${th[key]}px`; changed(); paintPreview(); });
    colors.push(field(t(label), r, out));
  }
  body.append(section(t('e.look.colors'), ...colors));

  const style = h('div', { class: 'seg', role: 'radiogroup', 'aria-label': t('e.look.cards') });
  const cur = () => (CARD_STYLES.includes(th.card_style) ? th.card_style : th.glass === false ? 'flat' : 'glass');
  const drawSeg = () => style.replaceChildren(...CARD_STYLES.map((s) => h('button', {
    class: `btn${cur() === s ? ' primary' : ''}`, type: 'button', role: 'radio', dataset: { cardStyle: s },
    'aria-checked': cur() === s ? 'true' : 'false', text: s === 'classic' ? 'PhoneBox' : t(`e.look.card.${s}`),
    onclick: () => { th.card_style = s; th.glass = s === 'glass' || s === 'classic'; changed(); drawSeg(); paintPreview(); },
  })));
  drawSeg();
  const font = h('select', { id: 'font-select', 'aria-label': t('e.look.font'), onchange: (e) => { th.font = e.target.value; changed(); paintPreview(); } },
    FONTS.map((f) => h('option', { value: f, text: t(`e.look.font.${f}`), selected: th.font === f })));
  body.append(section(t('e.look.cards'), style),
    section(t('e.look.font'), field(t('e.look.font'), font), h('p', { class: 'hint', text: t('e.look.font_hint') })));

  // wallpaper
  const wpImg = h('img', { class: 'wp-thumb', alt: '', hidden: !th.wallpaper, src: th.wallpaper ? `/api/wallpaper?rev=${th.wallpaper}` : '' });
  const file = h('input', { type: 'file', accept: 'image/png,image/jpeg', hidden: true, id: 'wp-file', onchange: async (e) => {
    const f = e.target.files?.[0];
    e.target.value = '';
    if (!f) return;
    try {
      const res = await fetch('/api/wallpaper', { method: 'PUT', body: f });
      const j = await res.json().catch(() => ({}));
      if (!res.ok) throw new Error(j.error || `HTTP ${res.status}`);
      th.wallpaper = j.rev;
      changed(); ctx.toast(t('e.look.wp_uploaded'), 'ok');
      wpImg.hidden = false; wpImg.src = `/api/wallpaper?rev=${j.rev}`;
      paintPreview();
    } catch (err) { ctx.toast(t('e.look.wp_failed', { msg: err.message }), 'bad'); }
  } });
  const dim = h('input', { type: 'range', min: 0, max: 100, value: th.wallpaper_dim ?? 45, id: 'wp-dim' });
  dim.addEventListener('input', () => { th.wallpaper_dim = Number(dim.value); changed(); paintPreview(); });
  body.append(section(t('e.look.wallpaper'),
    h('div', { class: 'row' },
      h('button', { class: 'btn', type: 'button', id: 'wp-choose', text: t('e.look.wp_choose'), onclick: () => file.click() }),
      h('button', { class: 'btn danger', type: 'button', id: 'wp-remove', text: t('e.look.wp_remove'), onclick: async () => {
        try { await ctx.api('DELETE', '/api/wallpaper'); } catch { /* already gone */ }
        th.wallpaper = ''; changed(); ctx.toast(t('e.look.wp_removed'), 'ok'); wpImg.hidden = true; paintPreview();
      } }), file),
    wpImg, field(t('e.look.wp_dim'), dim), h('p', { class: 'hint', text: t('e.look.wp_hint') })));

  const pv = h('div', { class: 'look-preview', id: 'look-preview' },
    h('div', { class: 'pv-card' }, h('b', { text: 'CPU' }), h('span', { text: '42%' })),
    h('div', { class: 'pv-card' }, h('b', { text: 'RAM' }), h('span', { text: '63%' })));
  function paintPreview() {
    const c = cur();
    pv.style.setProperty('--pv-bg', th.bg); pv.style.setProperty('--pv-fg', th.fg);
    pv.style.setProperty('--pv-accent', th.accent); pv.style.setProperty('--pv-tint', th.tint);
    pv.style.setProperty('--pv-radius', `${th.radius}px`); pv.style.setProperty('--pv-gap', `${th.gap}px`);
    pv.dataset.card = c;
    pv.dataset.font = th.font;
    pv.style.backgroundImage = th.wallpaper ? `linear-gradient(rgba(0,0,0,${(th.wallpaper_dim ?? 45) / 100}),rgba(0,0,0,${(th.wallpaper_dim ?? 45) / 100})),url(/api/wallpaper?rev=${th.wallpaper})` : '';
  }
  paintPreview();
  body.append(section(t('e.look.preview'), pv));
}

// ---------------------------------------------------------------- phones
const ago = (ms, now) => {
  if (!ms) return t('e.ph.never');
  const s = Math.max(0, Math.round((now - ms) / 1000));
  if (s < 10) return t('e.ph.now');
  if (s < 90) return t('e.ph.ago_s', { n: s });
  if (s < 5400) return t('e.ph.ago_m', { n: Math.round(s / 60) });
  if (s < 129600) return t('e.ph.ago_h', { n: Math.round(s / 3600) });
  return t('e.ph.ago_d', { n: Math.round(s / 86400) });
};

async function loadPhones() {
  try {
    const r = await ctx.api('GET', '/api/phones');
    phones = { list: r.phones ?? [], now: r.now ?? Date.now(), app: r.app, error: null };
  } catch (e) { phones.error = e.message; }
}

function phonesTab(body) {
  const { h } = ctx;
  const box = h('div', { id: 'phones-box' });
  body.append(h('h4', { text: t('e.ph.title') }), box, h('p', { class: 'hint', text: t('e.ph.hint') }));
  let editing = false;
  const draw = () => {
    if (editing) return; // do not wipe a name that is being typed
    if (phones.error) { box.replaceChildren(h('p', { class: 'bad', text: phones.error })); return; }
    if (!phones.list.length) { box.replaceChildren(h('p', { class: 'hint', id: 'phones-empty', text: t('e.ph.empty') })); return; }
    box.replaceChildren(h('table', { class: 'phones' },
      h('thead', {}, h('tr', {}, ['e.ph.name', 'e.ph.link', 'e.ph.page', 'e.ph.app', 'e.ph.seen', ''].map((k) => h('th', { text: k ? t(k) : '' })))),
      h('tbody', {}, phones.list.map((p) => phoneRow(p, (v) => { editing = v; if (!v) draw(); })))));
  };
  loadPhones().then(draw);
  phoneTimer = setInterval(() => loadPhones().then(draw), 3000);
}

function phoneRow(p, setEditing) {
  const { S, h, api, toast } = ctx;
  const pg = S.draft.pages.find((x) => x.id === p.page);
  const input = h('input', { type: 'text', value: p.name, maxLength: 40, 'aria-label': t('e.ph.name'), class: 'ph-name' });
  const rename = async () => {
    const name = input.value.trim();
    setEditing(false);
    if (!name || name === p.name) return;
    try { const r = await api('PUT', `/api/phones/${p.id}`, { name }); phones.list = r.phones ?? phones.list; toast(t('e.ph.renamed'), 'ok'); } catch (e) { toast(e.message, 'bad'); }
    await loadPhones();
  };
  input.addEventListener('focus', () => setEditing(true));
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter') input.blur(); if (e.key === 'Escape') { input.value = p.name; input.blur(); } });
  input.addEventListener('blur', rename);
  return h('tr', { dataset: { phone: p.id } },
    h('td', {}, h('i', { class: `dot ${p.online ? 'ok' : ''}`, title: p.online ? t('e.ph.online') : t('e.ph.offline') }), ' ', input),
    h('td', { text: p.via === 'usb' ? t('e.ph.usb') : t('e.ph.wifi') }),
    h('td', { class: 'ph-page', text: p.page ? (pg?.title || p.page) : t('e.ph.unknown') }),
    h('td', { text: !p.app || !phones.app ? '—' : p.app === phones.app ? t('e.ph.app_ok') : t('e.ph.app_old') }),
    h('td', { text: p.online ? t('e.ph.online') : ago(p.last_seen, phones.now) }),
    h('td', {}, h('button', {
      class: 'btn small danger', type: 'button', text: t('e.ph.revoke'), dataset: { act: 'revoke' },
      onclick: async (e) => {
        const b = e.currentTarget;
        if (!b.classList.contains('confirm')) { b.classList.add('confirm'); b.textContent = t('e.ph.revoke_sure'); setTimeout(() => { b.classList.remove('confirm'); b.textContent = t('e.ph.revoke'); }, 2500); return; }
        try { const r = await api('DELETE', `/api/phones/${p.id}`); phones.list = r.phones ?? []; toast(t('e.ph.revoked'), 'ok'); } catch (err) { toast(err.message, 'bad'); }
        await loadPhones();
        document.getElementById('phones-box')?.replaceChildren();
        render();
      },
    })));
}

// ---------------------------------------------------------------- Wi-Fi + pairing
const pair = { timer: null, attempt: null, done: true, base: 0, n: 0 };
function stopPair() { clearInterval(pair.timer); pair.timer = null; }

function wifi(body) {
  const { S, h, changed } = ctx;
  const savedOn = S.server.lan.enabled;
  const same = S.draft.lan.enabled === savedOn;
  const cb = h('input', {
    type: 'checkbox', id: 'lan-enabled', checked: S.draft.lan.enabled,
    onchange: (e) => { S.draft.lan.enabled = e.target.checked; changed(); render(); },
  });
  body.append(h('h4', { text: t('e.wifi.title') }),
    h('label', { class: 'check' }, cb, t('e.wifi.allow')),
    h('button', { class: 'btn', id: 'btn-pair', text: t('e.wifi.pair'), disabled: !(savedOn && same), onclick: startPair }),
    h('p', { class: 'hint', text: !same ? t('e.wifi.save_first') : savedOn ? t('e.wifi.hint_on') : t('e.wifi.hint_off') }));
}

async function startPair() {
  const { h, api, toast } = ctx;
  const dlg = document.getElementById('pair-dialog'), body = document.getElementById('pair-body');
  stopPair();
  pair.done = false; pair.n = 0;
  body.replaceChildren(h('h3', { text: t('e.pair.title') }), h('p', { class: 'muted', text: t('e.pair.starting') }));
  if (!dlg.open) dlg.showModal();
  let p;
  try { p = await api('POST', '/api/pair/start'); } catch (e) {
    pair.done = true;
    body.replaceChildren(h('h3', { text: t('e.pair.title') }), h('p', { class: 'bad', id: 'pair-error', text: e.message }));
    return;
  }
  pair.attempt = p.attempt;
  try { pair.base = (await api('GET', '/api/pair/status')).claims ?? 0; } catch { pair.base = 0; }
  const svg = p.qr ? `data:image/svg+xml;charset=utf-8,${encodeURIComponent(p.qr)}` : '';
  const left = h('b', { id: 'pair-left' });
  const status = h('p', { id: 'pair-status', class: 'muted', text: t('e.pair.waiting') });
  body.replaceChildren(h('h3', { text: t('e.pair.title') }), h('div', { class: 'pair' },
    svg ? h('img', { src: svg, alt: t('e.pair.qr_alt'), id: 'pair-qr' }) : h('div'),
    h('div', {},
      h('p', { class: 'muted', text: t('e.pair.scan') }),
      h('div', { class: 'code', id: 'pair-code', text: p.code }),
      h('p', { class: 'muted', text: t('e.pair.confirm') }),
      h('p', { class: 'check', id: 'pair-check', text: p.check }),
      h('p', { class: 'muted' }, `${t('e.pair.host')} `, h('b', { text: `${(p.hosts || []).join(', ') || '?'}:${p.port}` }), ` - ${t('e.pair.expires')} `, left),
      status)));
  const tick = async () => {
    if (pair.done) return;
    const remain = Math.max(0, Math.round((p.expires_at - Date.now()) / 1000));
    left.textContent = `${Math.floor(remain / 60)}:${String(remain % 60).padStart(2, '0')}`;
    if (remain <= 0) {
      pair.done = true; stopPair();
      status.className = 'bad'; status.textContent = t('e.pair.expired');
      status.after(h('button', { class: 'btn', id: 'pair-again', text: t('e.pair.new'), onclick: startPair }));
      return;
    }
    pair.n += 1;
    if (pair.n % 2 === 0) {
      try {
        const s = await api('GET', '/api/pair/status');
        if ((s.claims ?? 0) > pair.base && !pair.done) {
          pair.done = true; stopPair();
          status.className = 'ok'; status.textContent = t('e.pair.ok');
          toast(t('e.pair.toast'), 'ok');
        }
      } catch { /* transient */ }
    }
  };
  tick();
  pair.timer = setInterval(tick, 1000);
}

export async function closePair() {
  const wasActive = !pair.done;
  pair.done = true; stopPair();
  document.getElementById('pair-dialog').close();
  if (wasActive && pair.attempt != null) {
    try { await ctx.api('POST', '/api/pair/cancel', { attempt: pair.attempt }); } catch { /* ignore */ }
  }
}

// ---------------------------------------------------------------- secrets
function secrets(body) {
  const { S, h, api, toast } = ctx;
  body.append(h('h4', { text: t('e.sec.title') }), h('p', { class: 'hint', text: t('e.sec.hint') }));
  if (!S.secretsOk) { body.append(h('p', { class: 'hint', text: t('e.sec.local') })); return; }
  const list = h('div', { class: 'secret-list', id: 'secret-list' });
  const draw = () => {
    list.replaceChildren(...(S.secrets.length ? S.secrets.map((name) => h('div', { class: 'row secret-row', dataset: { secret: name } },
      h('code', { text: name }), h('span', { class: 'spacer' }),
      h('button', { class: 'btn small danger', type: 'button', text: t('e.delete'), onclick: async (e) => {
        const b = e.currentTarget;
        if (!b.classList.contains('confirm')) { b.classList.add('confirm'); b.textContent = t('e.sure'); setTimeout(() => { b.classList.remove('confirm'); b.textContent = t('e.delete'); }, 2500); return; }
        try { await api('PUT', '/api/secrets', { name, value: null }); await ctx.refreshSecrets(); toast(t('e.opt.secret_deleted', { name }), 'ok'); draw(); } catch (err) { toast(err.message, 'bad'); }
      } }))) : [h('p', { class: 'hint', text: t('e.sec.empty') })]));
  };
  draw();
  const nameIn = h('input', { type: 'text', placeholder: t('e.opt.secret_name'), 'aria-label': t('e.sec.name'), autocomplete: 'off', maxLength: 64, id: 'secret-name' });
  const valIn = h('input', { type: 'password', placeholder: t('e.opt.secret_value'), 'aria-label': t('e.sec.value'), autocomplete: 'new-password', id: 'secret-value' });
  body.append(list, h('div', { class: 'secret-form' }, nameIn, valIn,
    h('button', { class: 'btn primary', type: 'button', id: 'secret-add', text: t('e.sec.add'), onclick: async () => {
      const name = nameIn.value.trim();
      if (!/^[A-Za-z0-9_.-]{1,64}$/.test(name)) return toast(t('e.opt.secret_bad_name'), 'bad');
      if (!valIn.value) return toast(t('e.opt.secret_no_value'), 'bad');
      try {
        await api('PUT', '/api/secrets', { name, value: valIn.value });
        valIn.value = ''; nameIn.value = '';
        await ctx.refreshSecrets(); toast(t('e.opt.secret_saved', { name }), 'ok'); draw();
      } catch (e) { valIn.value = ''; toast(e.message, 'bad'); }
    } })));
}

// ---------------------------------------------------------------- import / export
function data(body) {
  const { S, h, toast } = ctx;
  const file = h('input', { type: 'file', accept: 'application/json,.json', hidden: true, id: 'import-file', onchange: async (e) => {
    const f = e.target.files?.[0];
    e.target.value = '';
    if (!f) return;
    try {
      const cfg = JSON.parse(await f.text());
      if (!cfg || !Array.isArray(cfg.pages)) throw new Error('pages?');
      const merged = { ...clone(S.draft), ...cfg, grid: { ...S.draft.grid, ...(cfg.grid ?? {}) },
        theme: { ...S.draft.theme, ...(cfg.theme ?? {}) }, lan: { ...S.draft.lan, ...(cfg.lan ?? {}) },
        config_rev: S.server.config_rev };
      for (const p of merged.pages) { p.accent ??= ''; p.tint ??= ''; p.widgets ??= []; for (const w of p.widgets) w.options ??= {}; }
      const errs = validate(merged, S.defs);
      if (errs.length) throw new Error(errs.slice(0, 3).join('; '));
      S.draft = merged; S.pageId = merged.pages[0]?.id ?? null; S.selId = null;
      await ctx.setLang(merged.theme.lang);
      ctx.renderAll(); ctx.changed(); toast(t('e.data.imported'), 'ok');
      document.getElementById('settings-dialog').close();
    } catch (err) { toast(t('e.data.import_bad', { msg: err.message }), 'bad'); }
  } });
  body.append(
    h('h4', { text: t('e.data.export_title') }), h('p', { class: 'hint', text: t('e.data.export_hint') }),
    h('button', { class: 'btn', id: 'btn-export', type: 'button', text: t('e.data.export'), onclick: () => {
      const blob = new Blob([JSON.stringify(S.draft, null, 2)], { type: 'application/json' });
      const a = h('a', { href: URL.createObjectURL(blob), download: 'rustbox-config.json' });
      document.body.append(a); a.click(); a.remove(); setTimeout(() => URL.revokeObjectURL(a.href), 1000);
    } }),
    h('h4', { text: t('e.data.import_title') }), h('p', { class: 'hint', text: t('e.data.import_hint') }),
    h('button', { class: 'btn', id: 'btn-import', type: 'button', text: t('e.data.import'), onclick: () => file.click() }), file,
    h('h4', { text: t('e.data.reset') }), h('p', { class: 'hint', text: t('e.data.reset_hint') }),
    h('button', { class: 'btn danger', id: 'btn-reset', type: 'button', text: t('e.data.reset'), onclick: (e) => {
      const b = e.currentTarget;
      if (!b.classList.contains('confirm')) { b.classList.add('confirm'); b.textContent = t('e.sure'); setTimeout(() => { b.classList.remove('confirm'); b.textContent = t('e.data.reset'); }, 2500); return; }
      const home = S.templates.find((x) => x.id === 'home') ?? S.templates[0];
      const fresh = { ...clone(S.draft), pages: [] };
      if (home) fresh.pages = [{ ...pageFromTemplate(fresh, home, S.defs), id: 'home' }];
      S.draft = fresh; S.pageId = fresh.pages[0]?.id ?? null; S.selId = null;
      ctx.renderAll(); ctx.changed(); toast(t('e.data.reset_done'), 'ok');
      document.getElementById('settings-dialog').close();
    } }));
}

// ---------------------------------------------------------------- general
function general(body) {
  const { S, h, changed } = ctx;
  const ru = currentLang() === 'ru';
  const display = () => (S.draft.display ??= { idle_return_sec: 90, ring_pages: false, home_page: '' });
  const idle = h('input', { type: 'number', min: 0, max: 3600, step: 1,
    id: 'idle-return-sec', value: S.draft.display?.idle_return_sec ?? 90,
    'aria-label': ru ? 'Возврат на домашнюю страницу' : 'Return home after',
    onchange: e => {
      const n = e.target.valueAsNumber;
      if (!Number.isInteger(n) || n < 0 || n > 3600) {
        e.target.value = S.draft.display?.idle_return_sec ?? 90;
        return;
      }
      display().idle_return_sec = n;
      changed();
    } });
  const ring = h('label', { class: 'check' }, h('input', { type: 'checkbox',
    id: 'ring-pages', checked: S.draft.display?.ring_pages === true,
    onchange: e => { display().ring_pages = e.target.checked; changed(); } }),
    ru ? 'Циклическое перелистывание страниц' : 'Wrap pages');
  body.append(h('h4', { text: ru ? 'Навигация на телефоне' : 'Phone navigation' }),
    field(ru ? 'Возврат домой, с' : 'Return home, s', idle), ring,
    h('p', { class: 'hint', text: ru ? '0 отключает автоматический возврат. На странице можно задать своё время.' : '0 disables idle return. Individual pages can override this.' }));
  const input = h('input', {
    type: 'text', id: 'ping-host', value: S.draft.ping_host, placeholder: '1.1.1.1',
    oninput: (e) => { S.draft.ping_host = e.target.value; changed(); },
  });
  body.append(h('h4', { text: t('e.gen.ping') }), field(t('e.gen.ping'), input), h('p', { class: 'hint', text: t('e.gen.ping_hint') }),
    h('h4', { text: t('e.gen.about') }),
    h('p', { class: 'muted', text: S.info ? t('e.gen.version', { version: S.info.version, os: S.info.os }) : '' }),
    h('p', { class: 'muted', text: `${t('e.look.language')}: ${currentLang()}` }));
}
