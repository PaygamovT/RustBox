// Pure layout/model helpers. Mirrors crates/protocol Config::validate so the editor never
// produces a layout the agent would reject.

export const KNOWN_TYPES = ['clock', 'stat', 'gauge', 'chart', 'meters', 'net', 'ping'];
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

/** First free slot (row-major) for a w*h rect, shrinking down to 1x1 if necessary. Null if full. */
export function findFreeSlot(page, grid, w, h) {
  w = Math.min(w, grid.cols);
  h = Math.min(h, grid.rows);
  for (let ww = w, hh = h; ww >= 1 && hh >= 1; ww = Math.max(1, ww - 1), hh = Math.max(1, hh - 1)) {
    for (let y = 0; y + hh <= grid.rows; y++) {
      for (let x = 0; x + ww <= grid.cols; x++) {
        const r = { x, y, w: ww, h: hh };
        if (canPlace(page, grid, r)) return r;
      }
    }
    if (ww === 1 && hh === 1) break;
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

export function pageFromTemplate(cfg, tpl) {
  return {
    id: uniquePageId(cfg, tpl.title),
    title: tpl.title,
    widgets: tpl.widgets.map((t, i) => ({
      id: `w${i + 1}`, type: t.type, x: t.x, y: t.y, w: t.w, h: t.h, options: clone(t.options ?? {}),
    })),
  };
}

/** Mirror of Config::validate. Returns a list of error strings (empty when valid). */
export function validate(cfg) {
  const errs = [];
  const { cols, rows } = cfg.grid;
  if (!Number.isInteger(cols) || cols < 1 || cols > MAX_GRID) errs.push(`grid.cols must be 1..=${MAX_GRID}, got ${cols}`);
  if (!Number.isInteger(rows) || rows < 1 || rows > MAX_GRID) errs.push(`grid.rows must be 1..=${MAX_GRID}, got ${rows}`);
  const pageIds = new Set();
  for (const p of cfg.pages) {
    if (!p.id) errs.push('page id must not be empty');
    else if (pageIds.has(p.id)) errs.push(`duplicate page id '${p.id}'`);
    pageIds.add(p.id);
    const ids = new Set();
    p.widgets.forEach((w, i) => {
      const name = `page '${p.id}' widget '${w.id}'`;
      if (!w.id) errs.push(`page '${p.id}' widget #${i} has an empty id`);
      else if (ids.has(w.id)) errs.push(`${name}: duplicate widget id`);
      ids.add(w.id);
      if (!KNOWN_TYPES.includes(w.type)) errs.push(`${name}: unknown widget type '${w.type}'`);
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
