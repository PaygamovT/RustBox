// Layout widgets: Smart Stack (`stack`) and `pagebuttons`: live previews and their option editors.
import { registerPreview, registerOptionControl, widgetHtml } from '/editor/render.js';

const strList = (v) => (Array.isArray(v) ? v.filter((x) => typeof x === 'string') : []);

/** `id=title` entries of the `labels` option as a map. */
function labelMap(list) {
  const m = {};
  for (const l of strList(list)) {
    const i = l.indexOf('=');
    if (i > 0 && l.slice(i + 1).trim()) m[l.slice(0, i).trim()] = l.slice(i + 1).trim();
  }
  return m;
}

registerPreview('pagebuttons', (w, ctx) => {
  const pages = ctx.pages ?? [];
  const ids = strList(w.options.ids).filter((id) => pages.some((p) => p.id === id));
  const shown = ids.length ? ids.map((id) => pages.find((p) => p.id === id)) : pages;
  const labels = labelMap(w.options.labels);
  const title = (w.options.title ?? '').trim();
  const btn = (p) => {
    const on = p.id === ctx.pageId;
    return `<div style="flex:1 1 20cqw;min-width:0;display:flex;align-items:center;justify-content:center;padding:2cqh 2cqw;border-radius:2.4cqmin;` +
      `font-size:min(30cqh,7cqw);white-space:nowrap;overflow:hidden;text-overflow:ellipsis;` +
      (on ? 'background:var(--pv-accent);color:var(--pv-bg);font-weight:700' : 'background:color-mix(in srgb,var(--pv-fg) 16%,var(--pv-bg))') +
      `">${ctx.esc(labels[p.id] || p.title || p.id)}</div>`;
  };
  return `<div style="display:flex;flex-direction:column;gap:2cqh;width:100%">` +
    (title ? `<div class="pv-sub" style="font-weight:700">${ctx.esc(title)}</div>` : '') +
    `<div style="display:flex;flex-wrap:wrap;gap:2cqmin;flex:1;align-content:stretch">${shown.map(btn).join('') || '<div class="pv-sub">No pages</div>'}</div></div>`;
});

/** Enabled children of a stack option value. */
const kids = (opt) => (Array.isArray(opt) ? opt : []).filter((e) => e && typeof e.type === 'string' && e.enabled !== false);

registerPreview('stack', (w, ctx) => {
  const list = kids(w.options.widgets).filter((e) => e.type !== 'stack');
  if (!list.length) return '<div class="pv-center pv-sub">Smart Stack: no active widgets</div>';
  const first = list[0];
  const def = ctx.defOf?.(first.type);
  const child = { id: `${w.id}.0`, type: first.type, options: first.options ?? {} };
  const feedIds = ctx.resolveFeedIds ? ctx.resolveFeedIds(def, child.options) : [];
  const inner = widgetHtml(child, { ...ctx, def, feedIds, feed: (id) => ctx.feeds?.[id] ?? null });
  const dots = w.options.showDots !== false && list.length > 1
    ? `<div style="display:flex;flex-direction:column;justify-content:center;gap:1.6cqh;padding-left:1.5cqw">${list.map((_, i) =>
      `<span style="width:1.6cqw;height:1.6cqw;min-width:5px;min-height:5px;border-radius:50%;background:${i === 0 ? 'var(--pv-accent)' : 'color-mix(in srgb,var(--pv-fg) 25%,var(--pv-bg))'}"></span>`).join('')}</div>`
    : '';
  return `<div style="display:flex;width:100%;height:100%;min-width:0"><div style="flex:1;display:flex;min-width:0">${inner}</div>${dots}</div>`;
});

registerOptionControl('pages', ({ h, cur, set, pages }) => {
  const chosen = strList(cur);
  const box = h('div', { class: 'multi', dataset: { opt: 'ids' } });
  const commit = (id, on) => {
    const i = chosen.indexOf(id);
    if (on && i < 0) chosen.push(id);
    if (!on && i >= 0) chosen.splice(i, 1);
    set([...chosen]);
  };
  box.append(...pages.map((p) => h('label', {},
    h('input', { type: 'checkbox', checked: chosen.includes(p.id), value: p.id, onchange: (e) => commit(p.id, e.target.checked) }),
    ` ${p.title || p.id}`)));
  if (!pages.length) box.append(h('small', { class: 'hint', text: 'No pages yet.' }));
  return box;
});

registerOptionControl('stack-widgets', ({ h, cur, set, defs, redraw }) => {
  const items = Array.isArray(cur) ? cur.map((e) => ({ ...e })) : [];
  const types = defs.filter((d) => d.type !== 'stack' && !d.hidden);
  const commit = () => set(items.map((e) => ({ ...e })));
  const box = h('div', { class: 'stack-widgets', dataset: { opt: 'widgets' } });
  const draw = () => {
    box.replaceChildren(...items.map((e, i) => {
      const optsIn = h('input', {
        type: 'text', class: 'stack-opts', placeholder: '{"key": "value"}', 'aria-label': `options of ${e.type}`,
        value: e.options && Object.keys(e.options).length ? JSON.stringify(e.options) : '',
        onchange: (ev) => {
          const t = ev.target.value.trim();
          if (!t) { delete e.options; ev.target.classList.remove('bad'); commit(); return; }
          try {
            const o = JSON.parse(t);
            if (!o || typeof o !== 'object' || Array.isArray(o)) throw new Error('not an object');
            e.options = o; ev.target.classList.remove('bad'); commit();
          } catch { ev.target.classList.add('bad'); }
        },
      });
      return h('div', { class: 'list-row stack-row' },
        h('input', { type: 'checkbox', checked: e.enabled !== false, title: 'Enabled', onchange: (ev) => { e.enabled = ev.target.checked; commit(); } }),
        h('select', { 'aria-label': `type ${i + 1}`, onchange: (ev) => { e.type = ev.target.value; delete e.options; commit(); draw(); } },
          types.map((d) => h('option', { value: d.type, text: d.name, selected: d.type === e.type })),
          types.some((d) => d.type === e.type) ? null : h('option', { value: e.type, text: e.type, selected: true })),
        optsIn,
        h('button', { class: 'btn icon', type: 'button', text: '\u25b2', title: 'Move up', disabled: i === 0, onclick: () => { [items[i - 1], items[i]] = [items[i], items[i - 1]]; commit(); draw(); } }),
        h('button', { class: 'btn icon', type: 'button', text: '\u25bc', title: 'Move down', disabled: i === items.length - 1, onclick: () => { [items[i + 1], items[i]] = [items[i], items[i + 1]]; commit(); draw(); } }),
        h('button', { class: 'btn icon', type: 'button', text: '\u2715', title: 'Remove', onclick: () => { items.splice(i, 1); commit(); draw(); } }));
    }),
    h('div', { class: 'row' },
      h('select', { id: 'stack-add', 'aria-label': 'Add a widget to the stack' },
        types.map((d) => h('option', { value: d.type, text: d.name }))),
      h('button', { class: 'btn small', type: 'button', text: '+ Add', onclick: () => {
        const t = box.querySelector('#stack-add').value;
        if (!t) return;
        items.push({ type: t, enabled: true }); commit(); draw();
      } })));
  };
  draw();
  void redraw;
  return box;
});
