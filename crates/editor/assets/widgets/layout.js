// Layout widgets: Smart Stack (`stack`) and `pagebuttons`: live previews and their option editors.
import { registerPreview, registerOptionControl, widgetHtml } from '/editor/render.js';
import { defaultOptions } from '/editor/model.js';
import { currentLang } from '/editor/i18n.js';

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

/** Which child of a stack shows its settings: `<stack id>` -> index (kept while the form is rebuilt). */
const openKid = new Map();

registerOptionControl('stack-widgets', ({ h, cur, set, defs, widget, optionRows, nameOf, iconOf }) => {
  const ru = currentLang() === 'ru';
  const items = Array.isArray(cur) ? cur.map((e) => ({ ...e, options: { ...e.options } })) : [];
  const types = defs.filter((d) => d.type !== 'stack' && !d.hidden)
    .map((d) => ({ type: d.type, name: nameOf(d.type) })).sort((a, b) => a.name.localeCompare(b.name));
  const commit = () => set(items.map((e) => ({ ...e, options: { ...e.options } })));
  const box = h('div', { class: 'kids', dataset: { opt: 'widgets' } });
  const swap = (a, b) => {
    [items[a], items[b]] = [items[b], items[a]];
    if (openKid.get(widget.id) === a) openKid.set(widget.id, b);
    else if (openKid.get(widget.id) === b) openKid.set(widget.id, a);
    commit(); draw();
  };
  const row = (e, i) => {
    const def = defs.find((d) => d.type === e.type);
    const open = openKid.get(widget.id) === i;
    const name = def ? nameOf(e.type) : e.type;
    const toggle = () => { if (open) openKid.delete(widget.id); else openKid.set(widget.id, i); draw(); };
    const small = (text, title, disabled, onclick) => h('button', { class: 'btn icon', type: 'button', text, title, 'aria-label': `${title}: ${name}`, disabled, onclick });
    return h('div', { class: `kid${open ? ' open' : ''}${e.enabled === false ? ' off' : ''}`, dataset: { kid: e.type } },
      h('div', { class: 'kid-head' },
        h('input', { type: 'checkbox', checked: e.enabled !== false, title: ru ? 'Показывать' : 'Show', 'aria-label': `${ru ? 'Показывать' : 'Show'}: ${name}`,
          onchange: (ev) => { e.enabled = ev.target.checked; commit(); draw(); } }),
        h('button', { class: 'kid-name', type: 'button', 'aria-expanded': String(open), title: ru ? 'Настройки' : 'Settings', onclick: toggle },
          iconOf(e.type), h('span', { text: name }), h('i', { class: 'chev', 'aria-hidden': 'true' })),
        small('\u25b2', ru ? 'Выше' : 'Move up', i === 0, () => swap(i, i - 1)),
        small('\u25bc', ru ? 'Ниже' : 'Move down', i === items.length - 1, () => swap(i, i + 1)),
        small('\u2715', ru ? 'Убрать' : 'Remove', false, () => {
          items.splice(i, 1);
          const o = openKid.get(widget.id);
          if (o === i) openKid.delete(widget.id); else if (o > i) openKid.set(widget.id, o - 1);
          commit(); draw();
        })),
      open ? h('div', { class: 'kid-opts' },
        !def ? h('p', { class: 'hint', text: ru ? 'Этот виджет здесь неизвестен' : 'Unknown widget' })
          : def.options.length ? optionRows(e, def, commit, draw, `opt-${i}`)
            : h('p', { class: 'hint', text: ru ? 'У этого виджета нет настроек' : 'This widget has no settings' })) : null);
  };
  const draw = () => {
    const add = h('select', { id: 'stack-add', 'aria-label': ru ? 'Какой виджет добавить' : 'Widget to add', onchange: () => {
      if (!add.value) return;
      items.push({ type: add.value, enabled: true, options: defaultOptions(defs.find((d) => d.type === add.value)) });
      openKid.set(widget.id, items.length - 1); // its settings come next
      commit(); draw();
    } }, h('option', { value: '', text: ru ? '+ Добавить виджет…' : '+ Add a widget…' }), types.map((d) => h('option', { value: d.type, text: d.name })));
    box.replaceChildren(...items.map(row), add);
  };
  draw();
  return box;
});
