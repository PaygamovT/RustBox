// Live-preview widget renderers (DOM/SVG). Used for the Live preview pane.

export const METRIC_LABELS = {
  cpu: 'CPU', ram: 'RAM', disk: 'Disk', net_down: 'Down', net_up: 'Up', ping: 'Ping',
};
const SERIES_COLORS = ['var(--accent)', '#f2a33a', '#5fd38d', '#e5635f', '#b58cff', '#4fd1d9'];

const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

export function fmtBps(v) {
  const units = ['B/s', 'KB/s', 'MB/s', 'GB/s'];
  let i = 0;
  v = Number(v) || 0;
  while (v >= 1024 && i < units.length - 1) { v /= 1024; i++; }
  return { num: v >= 100 || i === 0 ? v.toFixed(0) : v.toFixed(1), unit: units[i] };
}

/** { pct (0..100|null), num, unit, raw } for a metric of a State. */
export function metric(state, key) {
  if (!state) return { pct: null, num: '--', unit: '', raw: null };
  switch (key) {
    case 'cpu': return { pct: state.cpu.total, num: state.cpu.total.toFixed(0), unit: '%', raw: state.cpu.total };
    case 'ram': return { pct: state.ram.percent, num: state.ram.percent.toFixed(0), unit: '%', raw: state.ram.percent };
    case 'disk': {
      const d = state.disks?.[0];
      return d ? { pct: d.percent, num: d.percent.toFixed(0), unit: '%', raw: d.percent } : { pct: null, num: '--', unit: '', raw: null };
    }
    case 'net_down': { const f = fmtBps(state.net.down_bps); return { pct: null, ...f, raw: state.net.down_bps }; }
    case 'net_up': { const f = fmtBps(state.net.up_bps); return { pct: null, ...f, raw: state.net.up_bps }; }
    case 'ping': {
      const ms = state.ping.ms;
      return ms == null ? { pct: null, num: '--', unit: 'ms', raw: null } : { pct: null, num: ms.toFixed(0), unit: 'ms', raw: ms };
    }
    default: return { pct: null, num: '--', unit: '', raw: null };
  }
}

function clockHtml(opt) {
  const now = new Date();
  const hour12 = opt.hour24 === false;
  const t = now.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: opt.show_seconds ? '2-digit' : undefined, hour12 });
  const d = now.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long' });
  return `<div class="pv-center"><div class="pv-big">${esc(t)}</div>${opt.show_date !== false ? `<div class="pv-sub">${esc(d)}</div>` : ''}</div>`;
}

function statHtml(opt, state) {
  const key = opt.metric || 'cpu';
  const m = metric(state, key);
  return `<div class="pv-center"><div class="pv-label">${METRIC_LABELS[key] ?? esc(key)}</div>` +
    `<div class="pv-big">${m.num}<span class="pv-unit">${esc(m.unit)}</span></div></div>`;
}

function gaugeHtml(opt, state) {
  const key = opt.metric || 'cpu';
  const m = metric(state, key);
  const pct = m.pct != null ? m.pct : key === 'ping' && m.raw != null ? Math.min(100, m.raw) : 0;
  const r = 40, c = 2 * Math.PI * r;
  return `<div class="pv-center"><svg viewBox="0 0 100 100" class="pv-gauge"><circle cx="50" cy="50" r="${r}" class="pv-track"/>` +
    `<circle cx="50" cy="50" r="${r}" class="pv-arc" stroke-dasharray="${(c * pct / 100).toFixed(1)} ${c.toFixed(1)}" transform="rotate(-90 50 50)"/>` +
    `<text x="50" y="52" class="pv-gtext">${m.num}${esc(m.unit)}</text><text x="50" y="68" class="pv-glabel">${METRIC_LABELS[key] ?? esc(key)}</text></svg></div>`;
}

function chartHtml(opt, history) {
  const keys = Array.isArray(opt.metrics) && opt.metrics.length ? opt.metrics : ['cpu'];
  const W = 200, H = 80;
  let svg = '';
  const legend = [];
  keys.forEach((key, i) => {
    const vals = history.map((s) => metric(s, key).raw);
    const max = key === 'cpu' || key === 'ram' || key === 'disk' ? 100 : Math.max(1, ...vals.filter((v) => v != null));
    const pts = vals.map((v, j) => (v == null ? null : [(j / Math.max(1, 59)) * W, H - (v / max) * (H - 4) - 2]));
    const d = pts.filter(Boolean).map((p) => p.map((n) => n.toFixed(1)).join(',')).join(' ');
    const color = SERIES_COLORS[i % SERIES_COLORS.length];
    if (d) svg += `<polyline points="${d}" fill="none" stroke="${color}" stroke-width="1.5" vector-effect="non-scaling-stroke"/>`;
    legend.push(`<span style="color:${color}">${METRIC_LABELS[key] ?? esc(key)}</span>`);
  });
  return `<div class="pv-chart"><div class="pv-legend">${legend.join('')}</div>` +
    `<svg viewBox="0 0 ${W} ${H}" preserveAspectRatio="none">${[0.25, 0.5, 0.75].map((f) => `<line x1="0" x2="${W}" y1="${H * f}" y2="${H * f}" class="pv-gl"/>`).join('')}${svg}</svg></div>`;
}

function metersHtml(state) {
  const rows = [['cpu', 'CPU'], ['ram', 'RAM'], ['disk', 'Disk']].map(([k, l]) => {
    const m = metric(state, k);
    return `<div class="pv-meter"><span>${l}</span><div class="pv-bar"><i style="width:${m.pct ?? 0}%"></i></div><b>${m.num}%</b></div>`;
  });
  return `<div class="pv-meters">${rows.join('')}</div>`;
}

function netHtml(state) {
  const d = metric(state, 'net_down'), u = metric(state, 'net_up');
  return `<div class="pv-center pv-net"><div><span class="pv-arrow">&#9660;</span> ${d.num}<span class="pv-unit">${d.unit}</span></div>` +
    `<div><span class="pv-arrow up">&#9650;</span> ${u.num}<span class="pv-unit">${u.unit}</span></div></div>`;
}

function pingHtml(state) {
  const m = metric(state, 'ping');
  const host = state?.ping?.host ? `<div class="pv-sub">${esc(state.ping.host)}</div>` : '';
  return `<div class="pv-center"><div class="pv-label">Ping</div><div class="pv-big">${m.num}<span class="pv-unit">${m.unit}</span></div>${host}</div>`;
}

/** HTML for one widget given the latest State and the State history (oldest first, max 60). */
export function widgetHtml(w, state, history) {
  const o = w.options || {};
  switch (w.type) {
    case 'clock': return clockHtml(o);
    case 'stat': return statHtml(o, state);
    case 'gauge': return gaugeHtml(o, state);
    case 'chart': return chartHtml(o, history);
    case 'meters': return metersHtml(state);
    case 'net': return netHtml(state);
    case 'ping': return pingHtml(state);
    default: return `<div class="pv-center pv-sub">Unknown widget: ${esc(w.type)}</div>`;
  }
}

/** Render a whole page into `root` (a `.pv-grid` element). */
export function renderPage(root, cfg, page, state, history) {
  const { cols, rows } = cfg.grid;
  const t = cfg.theme;
  root.style.setProperty('--pv-bg', t.bg);
  root.style.setProperty('--pv-fg', t.fg);
  root.style.setProperty('--pv-accent', t.accent);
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
    el.innerHTML = `<div class="pv-card">${widgetHtml(w, state, history)}</div>`;
  }
  for (const el of [...root.children]) if (!seen.has(el.dataset.id)) el.remove();
}
