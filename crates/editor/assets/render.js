// Live-preview plumbing: a registry of per-type preview functions plus the page renderer.
// The built-in previews live in widgets/core.js; every other file in widgets/ is loaded by app.js.

export const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

const previews = new Map();

/** Register the preview of a widget type: `fn(widget, ctx) => html string`.
 *  ctx = { state, history, feeds, feed(id), feedIds, def, esc } (see widgets/README.md). */
export function registerPreview(type, fn) {
  previews.set(type, fn);
}

const optionControls = new Map();

/** Register an editor control for an option kind the core editor does not know (e.g. `pages`):
 *  `fn({ h, od, cur, set, redraw, pages, defs, widget })` returns a DOM element (see widgets/README.md). */
export function registerOptionControl(kind, fn) {
  optionControls.set(kind, fn);
}

export const optionControlFor = (kind) => optionControls.get(kind);

export const hasPreview = (type) => previews.has(type);

/** HTML for one widget. Unknown types (or a throwing preview) render a neutral placeholder. */
export function widgetHtml(w, ctx) {
  const fn = previews.get(w.type);
  if (fn) {
    try { return fn(w, ctx); } catch (e) { return placeholder(w, ctx, `preview error: ${e.message}`); }
  }
  return placeholder(w, ctx, 'no live preview yet');
}

function placeholder(w, ctx, note) {
  const d = ctx.def;
  return `<div class="pv-center pv-placeholder"><div class="pv-icon">${esc(d?.icon || '\u25a1')}</div>` +
    `<div class="pv-label">${esc(d?.name ?? w.type)}</div><div class="pv-sub">${esc(note)}</div></div>`;
}

/** Render a whole page into `root` (a `.pv-grid` element). `env` = { state, history, feeds, defOf, resolveFeedIds }. */
export function renderPage(root, cfg, page, env) {
  const { cols, rows } = cfg.grid;
  const t = cfg.theme;
  root.style.setProperty('--pv-bg', t.bg);
  root.style.setProperty('--pv-fg', t.fg);
  root.style.setProperty('--pv-accent', page?.accent || t.accent);
  root.style.setProperty('--pv-tint', page?.tint || t.tint || '#8b5cf6');
  root.dataset.card = t.card_style || (t.glass === false ? 'flat' : 'glass');
  root.dataset.font = t.font || '';
  root.classList.toggle('pv-glass', root.dataset.card === 'glass');
  const dim = 'rgba(0,0,0,' + ((t.wallpaper_dim ?? 45) / 100) + ')';
  root.style.backgroundImage = t.wallpaper
    ? `linear-gradient(${dim},${dim}),url("/api/wallpaper?rev=${encodeURIComponent(t.wallpaper)}")`
    : root.dataset.card === 'classic'
      ? 'radial-gradient(60% 80% at 78% 30%,color-mix(in srgb,var(--pv-tint) 16%,transparent),transparent 70%), radial-gradient(50% 60% at 10% 100%,color-mix(in srgb,var(--pv-tint) 6%,transparent),transparent 70%)' : '';
  root.style.setProperty('--pv-radius', `${t.radius}px`);
  root.style.setProperty('--pv-gap', `${t.gap}px`);
  root.style.setProperty('--cols', cols);
  root.style.setProperty('--rows', rows);
  root.style.aspectRatio = `${cols} / ${rows}`;
  const seen = new Set();
  for (const w of page?.widgets ?? []) {
    seen.add(w.id);
    let el = root.querySelector(`:scope > [data-id="${CSS.escape(w.id)}"]`);
    if (!el) {
      el = document.createElement('div');
      el.className = 'pv-widget';
      el.dataset.id = w.id;
      root.appendChild(el);
    }
    el.dataset.type = w.type;
    el.style.left = `calc(${w.x} / ${cols} * 100%)`;
    el.style.top = `calc(${w.y} / ${rows} * 100%)`;
    el.style.width = `calc(${w.w} / ${cols} * 100%)`;
    el.style.height = `calc(${w.h} / ${rows} * 100%)`;
    const def = env.defOf(w.type);
    const feedIds = env.resolveFeedIds(def, w.options);
    const ctx = {
      state: env.state, history: env.history, feeds: env.feeds, feedIds, feed: (id) => env.feeds[id] ?? null, def, esc,
      // for composite widgets (stack, pagebuttons)
      defOf: env.defOf, resolveFeedIds: env.resolveFeedIds, pages: cfg.pages, pageId: page.id,
    };
    el.innerHTML = `<div class="pv-card">${widgetHtml(w, ctx)}</div>`;
  }
  for (const el of [...root.children]) if (!seen.has(el.dataset.id)) el.remove();
}
