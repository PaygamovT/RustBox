// Previews of the web & data widgets of the "web-public" group: stocks, crypto, exchange, feeds,
// hackernews, guba, websites, html, image, push.
import { registerPreview } from '/editor/render.js';

const msg = (text, bad) => `<div class="pv-center pv-sub${bad ? ' bad' : ''}">${text}</div>`;
const UP = '#22c55e', DOWN = '#ef4444';

/** The widget's first feed, or `{ html }` with the message to show instead. */
function feedData(w, ctx, hint) {
  if (!ctx.feedIds.length) return { html: msg(ctx.esc(hint)) };
  const f = ctx.feed(ctx.feedIds[0]);
  if (!f) return { html: msg('Loading...') };
  if (!f.ok && (f.data == null || Object.keys(f.data).length === 0)) return { html: msg(ctx.esc(f.error || 'Unavailable'), true) };
  return { data: f.data, t: f.t };
}

const price = (x) => {
  if (x == null) return '';
  const a = Math.abs(x);
  return a >= 1000 ? x.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 }) : a >= 1 ? x.toFixed(2) : a === 0 ? '0' : a >= 0.01 ? x.toFixed(4) : x.toFixed(6);
};
const pct = (p) => (p > 0 ? '+' : '') + p.toFixed(2) + '%';

function spark(series, color, w = 100, h = 28) {
  if (!series || series.length < 2) return '';
  const lo = Math.min(...series), hi = Math.max(...series), span = hi - lo || 1;
  const pts = series.map((v, i) => `${(i / (series.length - 1) * w).toFixed(1)},${(hi === lo ? h / 2 : h - 1 - (v - lo) / span * (h - 2)).toFixed(1)}`).join(' ');
  return `<svg viewBox="0 0 ${w} ${h}" preserveAspectRatio="none" style="width:100%;height:100%"><polyline fill="none" stroke="${color}" stroke-width="1.6" vector-effect="non-scaling-stroke" points="${pts}"/></svg>`;
}

/** Price table: rows `{ label, sub, price, pct, series, error }`. */
function table(rows, rise, fall, ctx) {
  const body = rows.map((r) => {
    if (r.error) return `<div style="display:flex;justify-content:space-between;padding:1px 0"><b>${ctx.esc(r.label)}</b><span class="pv-sub">${ctx.esc(r.error)}</span></div>`;
    const c = r.pct > 0 ? rise : r.pct < 0 ? fall : 'inherit';
    return `<div style="display:grid;grid-template-columns:30% 1fr 34%;gap:2cqw;align-items:center;min-height:0">
      <div style="min-width:0"><b style="font-size:1.05em">${ctx.esc(r.label)}</b><div class="pv-sub" style="white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${ctx.esc(r.sub || '')}</div></div>
      <div style="height:70%;min-width:0">${spark(r.series, c)}</div>
      <div style="text-align:right"><b>${ctx.esc(r.price)}</b><div style="color:${c};font-size:.8em">${r.pct == null ? '' : pct(r.pct)}</div></div></div>`;
  }).join('');
  return `<div style="flex:1;display:flex;flex-direction:column;justify-content:space-evenly;gap:1cqh;font-size:min(9cqh,5cqw);min-height:0;overflow:hidden">${body}</div>`;
}

const head = (l, r) => `<div class="pv-label" style="display:flex;justify-content:space-between"><span>${l}</span><span>${r}</span></div>`;

registerPreview('stocks', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, 'Add symbols in the options'); if (!d) return html;
  const [rise, fall] = w.options.colours === 'red-up' ? [DOWN, UP] : [UP, DOWN];
  const rows = (d.quotes || []).map((q) => ({ label: q.symbol, sub: q.name !== q.symbol ? q.name : '', price: price(q.price), pct: q.pct, series: q.series, error: q.error }));
  if (w.options.mode === 'chart') {
    const [gr, gc] = String(w.options.chartGrid || '2*2').split(/[*x×]/).map((n) => Math.min(6, Math.max(1, parseInt(n, 10) || 2)));
    const tiles = rows.slice(0, gr * gc).map((r) => {
      const c = r.pct > 0 ? rise : r.pct < 0 ? fall : 'inherit';
      return `<div style="background:color-mix(in srgb,var(--pv-fg) 10%,transparent);border-radius:6px;padding:4px 6px;display:flex;flex-direction:column;min-height:0;min-width:0">
        <div style="display:flex;justify-content:space-between;font-size:min(8cqh,4.5cqw)"><b>${ctx.esc(r.label)}</b><b>${ctx.esc(r.price)}</b></div>
        <div style="text-align:right;color:${c};font-size:min(7cqh,4cqw)">${r.pct == null ? ctx.esc(r.error || '') : pct(r.pct)}</div><div style="flex:1;min-height:0">${spark(r.series, c, 100, 40)}</div></div>`;
    }).join('');
    return `<div style="flex:1;display:grid;grid-template-columns:repeat(${gc},1fr);grid-template-rows:repeat(${gr},1fr);gap:5px;min-height:0">${tiles}</div>`;
  }
  return table(rows, rise, fall, ctx);
});

registerPreview('crypto', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, 'Add CoinGecko coin ids in the options'); if (!d) return html;
  const rows = (d.coins || []).map((c) => ({ label: c.symbol, sub: c.name, price: price(c.price), pct: c.change_24h, series: c.spark }))
    .concat((d.missing || []).map((m) => ({ label: m, error: 'unknown coin id' })));
  return head('Crypto', `${ctx.esc((d.currency || '').toUpperCase())} / 24 h`) + table(rows, UP, DOWN, ctx);
});

registerPreview('exchange', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, 'Set a base and currencies in the options'); if (!d) return html;
  const rows = (d.rates || []).map((r) => ({ label: r.code, sub: `1 ${d.base}`, price: r.rate >= 100 ? r.rate.toFixed(2) : price(r.rate).replace(',', ''), pct: r.change_pct, series: r.trend }))
    .concat((d.unsupported || []).map((u) => ({ label: u, error: 'not available' })));
  return head('Exchange rates', ctx.esc(d.date || '')) + table(rows, UP, DOWN, ctx);
});

const age = (now, t) => {
  if (t == null) return '';
  const s = Math.floor((now - t) / 1000);
  return s < 0 ? '' : s < 60 ? 'now' : s < 3600 ? `${Math.floor(s / 60)}m` : s < 86400 ? `${Math.floor(s / 3600)}h` : `${Math.floor(s / 86400)}d`;
};

function list(items, ctx, lines) {
  const rows = items.map((i) => `<div style="min-width:0;display:flex;gap:6px"><b style="color:var(--pv-accent);min-width:1.4em;text-align:right">${ctx.esc(i.lead || '')}</b>
    <div style="min-width:0"><div style="display:-webkit-box;-webkit-line-clamp:${lines};-webkit-box-orient:vertical;overflow:hidden">${ctx.esc(i.text)}</div>
    <div class="pv-sub" style="white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${ctx.esc(i.meta || '')}</div></div></div>`).join('');
  return `<div style="flex:1;display:flex;flex-direction:column;gap:5px;overflow:hidden;font-size:min(8cqh,4.4cqw);min-height:0">${rows}</div>`;
}

registerPreview('feeds', (w, ctx) => {
  const { data: d, html, t } = feedData(w, ctx, 'Add feed addresses in the options'); if (!d) return html;
  const only = String(w.options.feed || '').trim().toLowerCase();
  const items = (d.items || []).filter((i) => !only || String(i.source).toLowerCase() === only).map((i) => ({
    text: i.title,
    meta: [w.options.showSource !== false ? i.source : '', w.options.showTime !== false ? age(t, i.t) : ''].filter(Boolean).join(' - '),
  }));
  if (!items.length) return msg(ctx.esc((d.feeds || []).map((f) => f.error).find(Boolean) || 'No headlines'), true);
  return (w.options.title ? head(ctx.esc(w.options.title), '') : '') + list(items, ctx, Number(w.options.lines) || 1);
});

registerPreview('hackernews', (w, ctx) => {
  const { data: d, html, t } = feedData(w, ctx, 'Hacker News'); if (!d) return html;
  const items = (d.stories || []).map((s, i) => ({ lead: i + 1, text: s.title, meta: [`${s.score} pts`, `${s.comments} comments`, s.domain, age(t, s.t)].filter(Boolean).join(' - ') }));
  return head('Hacker News', 'front page') + list(items, ctx, 2);
});

registerPreview('guba', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, 'Set a six-digit stock code in the options'); if (!d) return html;
  const items = (d.posts || []).map((p) => ({ text: p.title, meta: [p.author, `${p.reads} reads`, `${p.comments} replies`, (p.time || '').slice(5, 16)].filter(Boolean).join(' - ') }));
  return head('Stock forum', ctx.esc(d.code || '')) + (items.length ? list(items, ctx, 2) : msg('No posts'));
});

registerPreview('websites', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, 'Add sites in the options'); if (!d) return html;
  const sites = d.sites || [], up = sites.filter((s) => s.up).length;
  if (w.options.autoHide && up === sites.length) return msg('All sites up');
  const rows = sites.map((s) => `<div style="display:flex;align-items:center;gap:6px;min-width:0"><i style="width:.7em;height:.7em;border-radius:50%;background:${s.up ? UP : DOWN};flex:none"></i>
    <b style="flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${ctx.esc(s.name)}</b>
    <span class="pv-sub">${ctx.esc(s.up ? `${s.status}${w.options.times !== false && s.ms != null ? `  ${s.ms} ms` : ''}` : (s.error || `HTTP ${s.status}`))}</span></div>`).join('');
  return head('Website status', `<b style="color:${up === sites.length ? UP : DOWN}">${up}/${sites.length} up</b>`) +
    `<div style="flex:1;display:flex;flex-direction:column;justify-content:space-evenly;font-size:min(9cqh,5cqw);overflow:hidden">${rows}</div>`;
});

registerPreview('html', (w, ctx) => {
  const url = String(w.options.url || '').trim();
  let src = w.options.html || '';
  if (url) { const r = feedData(w, ctx, ''); if (!r.data) return r.html; src = r.data.html || ''; }
  // sandboxed without scripts: the phone shows the text of the page only
  return `<iframe sandbox srcdoc="${ctx.esc(`<style>body{font:13px sans-serif;color:#e8ecf4;margin:0}</style>${src}`)}" style="flex:1;border:0;width:100%;background:${w.options.transparent ? 'transparent' : 'none'}"></iframe>`;
});

registerPreview('image', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, 'Set an image address in the options'); if (!d) return html;
  const fit = w.options.fit === 'contain' ? 'contain' : 'cover';
  return `<div style="position:absolute;inset:0;border-radius:inherit;overflow:hidden"><img alt="" src="data:image/jpeg;base64,${d.jpeg}" style="width:100%;height:100%;object-fit:${fit}">
    ${w.options.caption ? `<div style="position:absolute;left:0;right:0;bottom:0;padding:3px 8px;background:#0008;color:#fff;font-size:min(8cqh,4cqw)">${ctx.esc(w.options.caption)}</div>` : ''}</div>`;
});

registerPreview('push', (w, ctx) => {
  const { data: f, html } = feedData(w, ctx, 'Set a key in the options'); if (!f) return html;
  const key = String(w.options.key || '');
  let d = f.data;
  const unit = w.options.unit || '';
  if (d == null) {
    return w.options.initialValue ? `<div class="pv-center"><div class="pv-big">${ctx.esc(w.options.initialValue)}<span class="pv-unit">${ctx.esc(unit)}</span></div></div>`
      : msg(key.startsWith('ntfy') ? 'No messages yet' : `Waiting for data<br>POST /api/push/${ctx.esc(key)}`);
  }
  const title = w.options.title || (d && typeof d === 'object' && !Array.isArray(d) && d.title) || '';
  const t = title ? `<div class="pv-label">${ctx.esc(title)}</div>` : '';
  const rowsOf = (a) => a.map((i) => (i && typeof i === 'object' ? [i.label ?? i.title ?? i.name ?? i.text ?? i.message ?? '', i.value ?? ''] : [i, '']));
  let rows = null;
  if (Array.isArray(d)) rows = rowsOf(d);
  else if (d && Array.isArray(d.messages)) rows = d.messages.map((m) => [m.title || m.message, m.title ? m.message : '']);
  else if (d && Array.isArray(d.items)) rows = rowsOf(d.items);
  const val = d && typeof d === 'object' && !Array.isArray(d) ? d.value : d;
  const num = Number(val);
  const style = w.options.style || 'auto';
  if (style === 'list' || (rows && !Number.isFinite(num))) {
    rows = rows || [[val, '']];
    return t + `<div style="flex:1;font-size:min(10cqh,5cqw);overflow:hidden">${rows.map(([a, b]) => `<div style="display:flex;justify-content:space-between;gap:6px"><span>${ctx.esc(String(a))}</span><b style="color:var(--pv-accent)">${ctx.esc(String(b))}</b></div>`).join('')}</div>`;
  }
  const hasRange = d && typeof d === 'object' && d.min != null && d.max != null;
  if (style === 'gauge' || (style === 'auto' && hasRange)) {
    const lo = Number(d?.min ?? w.options.min ?? 0), hi = Number(d?.max ?? w.options.max ?? 100);
    const fr = Math.max(0, Math.min(1, (num - lo) / ((hi - lo) || 1)));
    return t + `<div class="pv-center" style="width:80%"><div class="pv-big">${ctx.esc(String(val))}<span class="pv-unit">${ctx.esc((d && d.unit) || unit)}</span></div>
      <div class="pv-bar" style="margin-top:4cqh"><i style="width:${fr * 100}%"></i></div></div>`;
  }
  return t + `<div class="pv-center"><div class="pv-big">${ctx.esc(String(val))}<span class="pv-unit">${ctx.esc((d && d.unit) || unit)}</span></div></div>`;
});
