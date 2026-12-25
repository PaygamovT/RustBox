// Pure layout/model helpers. Mirrors crates/protocol Config::validate so the editor never
// produces a layout the agent would reject.

export const CATEGORIES = [
  'Computer', 'AI & code', 'Control Deck', 'Time', 'Personal', 'Weather & sky', 'Web & data', 'Layout',
];
export const MAX_GRID = 24;

export const clone = (v) => JSON.parse(JSON.stringify(v));

export function overlaps(a, b) {
  if (!a.w || !a.h || !b.w || !b.h) return false;
  return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
}

export function fits(r, cols, rows) {
  return (
    Number.isInteger(r.x) && Number.isInteger(r.y) && Number.isInteger(r.w) && Number.isInteger(r.h) &&
    r.x >= 0 && r.y >= 0 && r.w >= 1 && r.h >= 1 && r.x + r.w <= cols && r.y + r.h <= rows
  );
}

/** True if rect `r` is inside the grid and overlaps no widget of `page` except `ignoreId`. */
export function canPlace(page, grid, r, ignoreId) {
  if (!fits(r, grid.cols, grid.rows)) return false;
  return !page.widgets.some((w) => w.id !== ignoreId && overlaps(w, r));
}

/** Clamp a rect into the grid (size first, then position). */
export function clampRect(r, grid) {
  const w = Math.min(Math.max(1, r.w), grid.cols);
  const h = Math.min(Math.max(1, r.h), grid.rows);
  const x = Math.min(Math.max(0, r.x), grid.cols - w);
  const y = Math.min(Math.max(0, r.y), grid.rows - h);
  return { x, y, w, h };
}

/** Minimum size of a widget type (catalogue `min_w` / `min_h`, at least 1x1). */
export function minSize(def) {
  return { w: Math.max(1, def?.min_w ?? 1), h: Math.max(1, def?.min_h ?? 1) };
}

/** Group catalogue entries by category (fixed order, unknown categories last); `hidden` ones are
 *  dropped unless `dev`; `q` filters by name/type/desc. Returns [[category, defs]]. */
export function groupDefs(defs, { dev = false, q = '' } = {}) {
  const needle = q.trim().toLowerCase();
  const groups = new Map(CATEGORIES.map((c) => [c, []]));
  for (const d of defs) {
    if (d.hidden && !dev) continue;
    if (needle && !`${d.name} ${d.type} ${d.desc ?? ''}`.toLowerCase().includes(needle)) continue;
    const cat = d.category || 'Other';
    if (!groups.has(cat)) groups.set(cat, []);
    groups.get(cat).push(d);
  }
  return [...groups].filter(([, list]) => list.length);
}

/** First free slot (row-major) for a w*h rect, shrinking towards (minW, minH) if necessary. Null if full. */
export function findFreeSlot(page, grid, w, h, minW = 1, minH = 1) {
  // Try every allowed aspect ratio, largest area first. A narrow gap
  // can still accommodate a full-height widget, and vice versa.
  const sizes = [];
  for (let ww = Math.min(w, grid.cols); ww >= minW; ww--) {
    for (let hh = Math.min(h, grid.rows); hh >= minH; hh--) sizes.push([ww, hh]);
  }
  sizes.sort(([aw, ah], [bw, bh]) => bw * bh - aw * ah);
  for (const [ww, hh] of sizes) {
    for (let y = 0; y + hh <= grid.rows; y++) {
      for (let x = 0; x + ww <= grid.cols; x++) {
        const r = { x, y, w: ww, h: hh };
        if (canPlace(page, grid, r)) return r;
      }
    }
  }
  return null;
}

export function nextId(prefix, used) {
  const set = new Set(used);
  for (let i = 1; ; i++) if (!set.has(prefix + i)) return prefix + i;
}

export function slug(title) {
  const s = String(title).toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '');
  return s || 'page';
}

export function uniquePageId(cfg, title) {
  const used = new Set(cfg.pages.map((p) => p.id));
  const base = slug(title);
  if (!used.has(base)) return base;
  for (let i = 2; ; i++) if (!used.has(`${base}-${i}`)) return `${base}-${i}`;
}

/** Defaults for a widget type from the catalogue. */
export function defaultOptions(def) {
  const o = {};
  for (const opt of def?.options ?? []) o[opt.key] = clone(opt.default);
  return o;
}

/** `when` condition of an option against the current options (defaults fill the gaps). */
export function optionVisible(def, od, options) {
  if (!od.when) return true;
  const other = def.options.find((o) => o.key === od.when.key);
  const cur = options?.[od.when.key] ?? other?.default;
  const any = od.when.includes_any ?? od.when.includesAny;
  if (Array.isArray(any) && any.length) return (Array.isArray(cur) ? cur : [cur]).some((v) => any.includes(v));
  return JSON.stringify(cur) === JSON.stringify(od.when.eq);
}

const PLACE = /^(.+)@(-?\d+(?:\.\d+)?),(-?\d+(?:\.\d+)?)$/;

/** What to show for a `place` option: the label of a chosen place, else the text as it is. */
export const placeLabel = (v) => PLACE.exec(v ?? '')?.[1] ?? (v || '');

/** Option value of a found place: `<name>, <region>, <country>@<lat>,<lon>`. */
export function placeValue(p) {
  const parts = [p.name, p.region, p.country].filter(Boolean).map((s) => String(s).replace(/@/g, ' '));
  // "Seoul, Seoul" says nothing new
  const label = parts.filter((s, i) => parts.indexOf(s) === i).join(', ');
  return `${label}@${Number(p.lat.toFixed(4))},${Number(p.lon.toFixed(4))}`;
}

const isStrList = (v) => Array.isArray(v) && v.every((x) => typeof x === 'string');

/** Mirror of the option checks of Config::validate. Returns an error string or null. */
export function checkOption(od, v) {
  switch (od.kind) {
    case 'bool': return typeof v === 'boolean' ? null : 'expected a boolean';
    case 'number': {
      if (typeof v !== 'number' || !Number.isFinite(v)) return 'expected a number';
      if (od.min != null && v < od.min) return `expected a number >= ${od.min}`;
      if (od.max != null && v > od.max) return `expected a number <= ${od.max}`;
      return null;
    }
    case 'string': case 'text': case 'color': case 'secret': case 'url': case 'time': case 'page': case 'place':
      return typeof v === 'string' ? null : 'expected a string';
    case 'list': return isStrList(v) ? null : 'expected a list of strings';
    case 'enum': return typeof v === 'string' && od.values.includes(v) ? null : `expected one of ${od.values.join(', ')}`;
    case 'multi': return isStrList(v) && v.every((x) => od.values.includes(x)) ? null : `expected a list with values from ${od.values.join(', ')}`;
    default: return null;
  }
}

/** Feed ids of a widget: `{key}` templates filled from its options; unresolved ones are skipped. */
export function resolveFeedIds(def, options) {
  const out = [];
  for (const tpl of def?.feeds ?? []) {
    let ok = true;
    const id = tpl.replace(/\{([^}]*)\}/g, (_, k) => {
      // Match protocol::feed::fill_template for old configs and multi-selects.
      const v = Object.hasOwn(options ?? {}, k) ? options[k] : def.options?.find(o => o.key === k)?.default;
      if (Array.isArray(v)) {
        const parts = v.filter(item => typeof item === 'string').map(item => item.trim()).filter(Boolean);
        if (parts.length) return parts.join(',');
      }
      if ((typeof v === 'string' && v) || typeof v === 'number' || typeof v === 'boolean') return String(v);
      ok = false;
      return '';
    });
    if (ok) out.push(id);
  }
  return out;
}

/** Widgets of a template whose type is not in the catalogue of this agent (`pending_types`) are left out. */
export function pageFromTemplate(cfg, tpl, defs = null) {
  const pending = new Set(tpl.pending_types ?? []);
  if (defs) for (const t of tpl.widgets) if (!defs.some((d) => d.type === t.type)) pending.add(t.type);
  return {
    id: uniquePageId(cfg, tpl.title),
    title: tpl.title,
    icon: tpl.icon || '',
    enabled: true,
    sub_page: false,
    idle_sec: null,
    widgets: tpl.widgets.filter((t) => !pending.has(t.type)).map((t, i) => ({
      id: `w${i + 1}`, type: t.type, x: t.x, y: t.y, w: t.w, h: t.h, options: clone(t.options ?? {}),
    })),
  };
}

/** Mirror of Config::validate. Returns a list of error strings (empty when valid). */
export function validate(cfg, defs = []) {
  const errs = [];
  const { cols, rows } = cfg.grid;
  if (!Number.isInteger(cols) || cols < 1 || cols > MAX_GRID) errs.push(`grid.cols must be 1..=${MAX_GRID}, got ${cols}`);
  if (!Number.isInteger(rows) || rows < 1 || rows > MAX_GRID) errs.push(`grid.rows must be 1..=${MAX_GRID}, got ${rows}`);
  const hex = /^#[0-9a-fA-F]{6}$/;
  if (cfg.theme?.wallpaper_dim > 100) errs.push('theme.wallpaper_dim must be 0..=100');
  if (cfg.display && (!Number.isInteger(cfg.display.idle_return_sec) || cfg.display.idle_return_sec < 0 || cfg.display.idle_return_sec > 3600)) {
    errs.push('display.idle_return_sec must be 0..=3600');
  }
  const pageIds = new Set();
  for (const p of cfg.pages) {
    if (p.idle_sec != null && (!Number.isInteger(p.idle_sec) || p.idle_sec < 0 || p.idle_sec > 3600)) errs.push(`page '${p.id}' idle_sec must be 0..=3600`);
    if (p.icon && [...p.icon].length > 16) errs.push(`page '${p.id}' icon must be at most 16 characters`);
    for (const k of ['accent', 'tint']) if (p[k] && !hex.test(p[k])) errs.push(`page '${p.id}' ${k} must be #rrggbb`);
    if (!p.id) errs.push('page id must not be empty');
    else if (pageIds.has(p.id)) errs.push(`duplicate page id '${p.id}'`);
    pageIds.add(p.id);
    const ids = new Set();
    p.widgets.forEach((w, i) => {
      const name = `page '${p.id}' widget '${w.id}'`;
      if (!w.id) errs.push(`page '${p.id}' widget #${i} has an empty id`);
      else if (ids.has(w.id)) errs.push(`${name}: duplicate widget id`);
      ids.add(w.id);
      const def = defs.find((d) => d.type === w.type);
      if (!def) errs.push(`${name}: unknown widget type '${w.type}'`);
      else {
        for (const od of def.options) {
          const v = w.options?.[od.key];
          if (v === undefined) continue;
          const e = checkOption(od, v);
          if (e) errs.push(`${name} option '${od.key}': ${e}`);
        }
      }
      if (!(w.w >= 1 && w.h >= 1)) errs.push(`${name}: size must be at least 1x1`);
      else if (w.x < 0 || w.y < 0 || w.x + w.w > cols || w.y + w.h > rows) {
        errs.push(`${name}: does not fit the ${cols}x${rows} grid (x=${w.x}, y=${w.y}, w=${w.w}, h=${w.h})`);
      }
    });
    p.widgets.forEach((a, i) => {
      for (const b of p.widgets.slice(i + 1)) {
        if (overlaps(a, b)) errs.push(`page '${p.id}': widgets '${a.id}' and '${b.id}' overlap`);
      }
    });
  }
  return errs;
}

/** Compare configs ignoring the server-owned revision counter. */
export function sameConfig(a, b) {
  const strip = (c) => JSON.stringify({ ...c, config_rev: 0 });
  return strip(a) === strip(b);
}
