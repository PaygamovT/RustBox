// Previews of the "system" group (Computer): stat, gauge, chart, meters (full option versions that replace
// the MVP previews of core.js), gpu, topprocs, processes, docker, apps, batteries, computer-time, chargecare.
// Feeds: sys-x, sys-procs, sys-docker, sys-apps, sys-battery, sys-ctime (docs/PROTOCOL.md section 14).
import { registerPreview, esc } from '/editor/render.js';
import { fmtBps } from './core.js';

const GB = 1024 ** 3;
const COLORS = ['var(--pv-accent)', '#f2a33a', '#5fd38d', '#b58cff'];
const WARN = '#f5b13d', ERR = '#ff5c5c', OK = '#4cd97a';
const num = (v) => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const gbText = (b) => { const g = b / GB; return g >= 10 ? g.toFixed(0) : g.toFixed(1); };
const shortGpu = (n) => String(n || 'GPU').replace(/\((TM|R)\)/gi, '').replace(/^(NVIDIA|AMD|Intel)\s+/i, '').replace(/\s+/g, ' ').trim();
const cpuModel = (n) => String(n || '').replace(/\((TM|R)\)/gi, ' ').replace(/\b\d+(st|nd|rd|th) Gen\b/gi, ' ')
  .replace(/\s*@\s*[\d.]+\s*GHz/gi, ' ').replace(/\bwith\s+Radeon\b.*$/i, ' ').replace(/\b(AMD|Intel|CPU|Processor|\d+-Core)\b/gi, ' ').replace(/\s+/g, ' ').trim();
const feedData = (c) => { const f = c.feed(c.feedIds[0]); return f && f.ok ? f.data : null; };

const METRICS = {
  cpu: { label: 'CPU', name: 'Processor', c: 0 }, gpu: { label: 'GPU', name: 'Graphics', c: 1 },
  ram: { label: 'RAM', name: 'Memory', c: 2 }, swap: { label: 'SWAP', name: 'Swap', c: 3 },
  vram: { label: 'VRAM', name: 'Video memory', c: 3 }, net: { label: 'NETWORK', name: 'Network', c: 0 },
  down: { label: 'DOWNLOAD', name: 'Download', c: 0 }, up: { label: 'UPLOAD', name: 'Upload', c: 2 },
  ping: { label: 'PING', name: 'Ping', c: 3 }, gputemp: { label: 'GPU TEMP', name: 'GPU temperature', c: 0, hot: [75, 85] },
  hotspot: { label: 'HOT SPOT', name: 'GPU hot spot', c: 2, hot: [90, 100] }, gpupower: { label: 'GPU POWER', name: 'GPU power', c: 3 },
  gpuclock: { label: 'GPU CLOCK', name: 'GPU clock', c: 1 }, cputemp: { label: 'CPU TEMP', name: 'CPU temperature', c: 0, hot: [75, 85] },
  cpupower: { label: 'CPU POWER', name: 'CPU power', c: 2 }, disk: { label: 'DISK', name: 'Disk', c: 1 },
};
const ALIAS = { net_down: 'down', net_up: 'up' };
const keyOf = (k) => (ALIAS[k] ?? k);

/** { text, unit, pct, sub, value } of a metric (mirror of the phone's widgets/system/metrics.rs). */
export function reading(key, state, x, statTile = false) {
  const none = (sub = '') => ({ text: '\u2014', unit: '', pct: null, sub, value: null });
  const g = x?.gpus?.[0];
  const ok = (v, unit, pct, sub = '') => ({ text: v.toFixed(0), unit, pct, sub, value: v });
  switch (key) {
    case 'cpu': {
      if (!state) return none();
      const parts = [num(x?.cpu?.temp) != null ? `${x.cpu.temp.toFixed(0)}\u00b0C` : null, num(x?.cpu?.power) != null ? `${x.cpu.power.toFixed(0)} W` : null].filter(Boolean);
      return ok(state.cpu.total, '%', state.cpu.total, parts.length ? parts.join(' \u00b7 ') : cpuModel(x?.cpu?.name));
    }
    case 'gpu': {
      if (!g) return none('No GPU data');
      if (num(g.util) == null) return none(shortGpu(g.name));
      const parts = [num(g.temp) != null ? `${g.temp.toFixed(0)}\u00b0C` : null, num(g.power) != null ? `${g.power.toFixed(0)} W` : null].filter(Boolean);
      return ok(g.util, '%', g.util, parts.join(' \u00b7 ') || shortGpu(g.name));
    }
    case 'ram': {
      if (!state || !state.ram.total) return none();
      const pct = (state.ram.used / state.ram.total) * 100, sub = `${(state.ram.used / GB).toFixed(1)} / ${Math.round(state.ram.total / GB)} GB`;
      return statTile ? ok(pct, '%', pct, sub) : { text: (state.ram.used / GB).toFixed(1), unit: 'GB', pct, sub, value: pct };
    }
    case 'swap': {
      const s = x?.swap;
      if (!s || !s.total) return none('No swap');
      return { text: (s.used / GB).toFixed(1), unit: 'GB', pct: (s.used / s.total) * 100, sub: `${(s.used / GB).toFixed(1)} / ${(s.total / GB).toFixed(1)} GB`, value: s.used / GB };
    }
    case 'vram': {
      const m = gpuMem(g);
      return m ? ok((m.used / m.total) * 100, '%', (m.used / m.total) * 100, `${gbText(m.used)} / ${gbText(m.total)} GB`) : none('No GPU data');
    }
    case 'net': case 'down': case 'up': {
      if (!state) return none();
      const v = key === 'up' ? state.net.up_bps : state.net.down_bps, f = fmtBps(v);
      const sub = key === 'net' ? `Up ${fmtBps(state.net.up_bps).num} ${fmtBps(state.net.up_bps).unit}${state.ping?.ms != null ? ` \u00b7 ${state.ping.ms.toFixed(0)} ms` : ''}` : '';
      return { text: f.num, unit: f.unit, pct: null, sub, value: v };
    }
    case 'ping': return state?.ping?.ms != null ? ok(state.ping.ms, 'ms', null, state.ping.host) : none(state?.ping?.host || '');
    case 'gputemp': return num(g?.temp) != null ? ok(g.temp, '\u00b0C', g.temp, [num(g.hot_spot) != null ? `Hot spot ${g.hot_spot.toFixed(0)}\u00b0` : null, fan(g), num(g.clock) != null ? `${g.clock.toFixed(0)} MHz` : null].filter(Boolean).join(' \u00b7 ') || 'Temperature') : none(g ? 'No temperature data' : 'No GPU data');
    case 'hotspot': return num(g?.hot_spot) != null ? ok(g.hot_spot, '\u00b0C', (g.hot_spot / 110) * 100, num(g.temp) != null ? `Edge ${g.temp.toFixed(0)}\u00b0` : '') : none('needs LibreHardwareMonitor');
    case 'gpupower':
      if (num(g?.power) != null) return ok(g.power, 'W', (g.power / (g.power_limit || 100)) * 100, g.power_limit ? `of ${g.power_limit.toFixed(0)} W limit` : shortGpu(g.name));
      return num(g?.power_pct) != null ? ok(g.power_pct, '%', g.power_pct, 'of the power limit') : none(g ? 'No power data' : 'No GPU data');
    case 'gpuclock': return num(g?.clock) != null ? ok(g.clock, 'MHz', (g.clock / 3000) * 100, num(g.mem_clock) != null ? `Memory ${g.mem_clock.toFixed(0)} MHz` : '') : none('No clock data');
    case 'cputemp': return num(x?.cpu?.temp) != null ? ok(x.cpu.temp, '\u00b0C', x.cpu.temp, cpuModel(x.cpu.name)) : none('needs LibreHardwareMonitor');
    case 'cpupower': return num(x?.cpu?.power) != null ? ok(x.cpu.power, 'W', (x.cpu.power / 150) * 100, cpuModel(x.cpu.name)) : none('needs LibreHardwareMonitor');
    case 'disk': { const d = state?.disks?.[0]; return d ? ok(d.percent, '%', d.percent, d.name) : none(); }
    default: return none();
  }
}

const fan = (g) => (num(g?.fan) != null ? `Fan ${g.fan.toFixed(0)}%` : num(g?.fan_rpm) != null ? `Fan ${g.fan_rpm.toFixed(0)} rpm` : null);

export function gpuMem(g) {
  if (!g) return null;
  if (g.integrated && g.shared_total > 0) return { label: 'GPU memory', used: (g.vram_used || 0) + (g.shared_used || 0), total: (g.vram_total || 0) + g.shared_total };
  return g.vram_total > 0 ? { label: 'VRAM', used: g.vram_used || 0, total: g.vram_total } : null;
}

const level = (key, r) => {
  if (r.value == null) return 0;
  const hot = METRICS[key]?.hot;
  if (hot) return r.value > hot[1] ? 2 : r.value > hot[0] ? 1 : 0;
  return key === 'gpuclock' || r.pct == null ? 0 : r.pct >= 95 ? 2 : r.pct >= 85 ? 1 : 0;
};
const tint = (key, r) => [COLORS[METRICS[key].c], WARN, ERR][level(key, r)];

/** Normalised (0..1) history of a metric, newest last. */
function series(key, ctx, x, floorBps) {
  const feedKey = { gpu: 'gpu', vram: 'vram', swap: 'swap', gputemp: 'gputemp', hotspot: 'hotspot', gpupower: 'gpupower', gpuclock: 'gpuclock', cputemp: 'cputemp', cpupower: 'cpupower' }[key];
  let vals;
  if (feedKey) vals = (x?.hist?.[feedKey] ?? []).slice(-60);
  else {
    vals = ctx.history.map((s) => {
      switch (key) {
        case 'cpu': return s.cpu.total;
        case 'ram': return s.ram.percent;
        case 'disk': return s.disks?.[0]?.percent ?? 0;
        case 'net': case 'down': return s.net.down_bps;
        case 'up': return s.net.up_bps;
        case 'ping': return s.ping.ms ?? 0;
        default: return 0;
      }
    });
  }
  const peak = Math.max(0, ...vals);
  const g = x?.gpus?.[0];
  let max = 100;
  if (key === 'net' || key === 'down' || key === 'up') max = Math.max(peak, floorBps, 100 * 1024);
  else if (key === 'ping') max = Math.max(peak, 50);
  else if (key === 'hotspot') max = 110;
  else if (key === 'gpupower') max = g?.power != null ? Math.max(g.power_limit || 50, peak, 50) : 100;
  else if (key === 'gpuclock') max = Math.max(peak, 1000) * 1.1;
  else if (key === 'cpupower') max = Math.max(peak, 50);
  return { vals: vals.map((v) => Math.min(1, Math.max(0, v / max))), max };
}

const spark = (vals, color, w = 200, h = 60, fill = false) => {
  if (vals.length < 2) return '';
  const pts = vals.map((v, i) => `${((i / 59) * w + (w - (vals.length - 1) / 59 * w)).toFixed(1)},${(h - v * (h - 3) - 1.5).toFixed(1)}`).join(' ');
  return `<svg viewBox="0 0 ${w} ${h}" preserveAspectRatio="none" style="width:100%;height:100%;display:block">` +
    (fill ? `<polyline points="${pts} ${w},${h} ${w - (vals.length - 1) / 59 * w},${h}" fill="${color}" fill-opacity=".14" stroke="none"/>` : '') +
    `<polyline points="${pts}" fill="none" stroke="${color}" stroke-width="2" vector-effect="non-scaling-stroke" stroke-linejoin="round"/></svg>`;
};

const wrap = (inner, style = '') => `<div style="flex:1;min-width:0;display:flex;flex-direction:column;${style}">${inner}</div>`;
const label = (t) => `<div class="pv-label" style="text-transform:none;letter-spacing:0;font-size:min(7cqh,3.5cqw)">${esc(t)}</div>`;
const sub = (t) => `<div class="pv-sub" style="white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${esc(t)}</div>`;
const bar = (pct, color) => `<div class="pv-bar" style="height:.55em"><i style="width:${Math.max(0, Math.min(100, pct ?? 0))}%;background:${color}"></i></div>`;
const row = (name, text, pct, color) => `<div style="font-size:min(11cqh,5cqw);margin-bottom:1.2cqh"><div style="display:flex;justify-content:space-between;gap:6px"><span style="opacity:.7">${esc(name)}</span><b>${esc(text)}</b></div>${bar(pct, color)}</div>`;
const empty = (t) => `<div class="pv-center pv-sub">${esc(t)}</div>`;
const small = (t) => `<span style="opacity:.6;font-size:.8em">${esc(t)}</span>`;

registerPreview('stat', (w, c) => {
  const o = w.options || {}, key = keyOf(o.metric || 'cpu'), m = METRICS[key] ?? METRICS.cpu, x = feedData(c);
  const r = reading(key in METRICS ? key : 'cpu', c.state, x, true);
  const k = key in METRICS ? key : 'cpu';
  let lab = m.label, line = r.sub;
  if (key === 'swap' && r.pct != null) lab = `SWAP (${r.pct.toFixed(0)}%)`;
  if (o.details && key === 'cpu' && x?.cpu?.name) lab = `CPU \u00b7 ${cpuModel(x.cpu.name)}`;
  if (o.details && key === 'gpu' && x?.gpus?.[0]) {
    const g = x.gpus[0];
    lab = `GPU \u00b7 ${shortGpu(g.name).replace(/^GeForce\s+/i, '')}`;
    line = [num(g.temp) != null ? `${g.temp.toFixed(0)}\u00b0C` : null, num(g.power) != null ? `${g.power.toFixed(0)} W` : null, fan(g)].filter(Boolean).join(' \u00b7 ') || line;
  }
  const { vals } = series(k, c, x, (Number(o.netMinKBps) || 0) * 1000);
  const color = { cpu: '#2dd4bf', gpu: '#83e760', ram: '#af93ff', net: '#ffb142' }[k] || COLORS[m.c];
  if (document.documentElement.lang === 'ru' && k === 'net') {
    lab = 'СЕТЬ';
    line = line.replace('Up ', 'Отдача ').replace(' ms', ' мс');
  }
  return wrap(`<strong style="color:${color};font-size:min(11cqh,7cqw)">${esc(lab)}</strong>
    <div class="pv-big" style="color:${level(k, r) ? tint(k, r) : 'inherit'};font-size:min(35cqh,18cqw);font-weight:550">${esc(r.text)}<span class="pv-unit">${esc(r.unit)}</span></div>
    ${sub(line)}<div style="flex:1;min-height:0;margin-top:3cqh">${spark(vals, color, 200, 60, true)}</div>`);
});

registerPreview('gauge', (w, c) => {
  const key = keyOf((w.options || {}).metric || 'cpu'), k = key in METRICS ? key : 'cpu', x = feedData(c), r = reading(k, c.state, x);
  const R = 40, C = 2 * Math.PI * R * 0.75, f = Math.max(0, Math.min(1, (r.pct ?? 0) / 100));
  return `<div class="pv-center"><svg viewBox="0 0 100 100" class="pv-gauge"><circle cx="50" cy="50" r="${R}" fill="none" class="pv-track" stroke-dasharray="${C.toFixed(1)} 999" transform="rotate(135 50 50)" stroke-linecap="round"/>` +
    `<circle cx="50" cy="50" r="${R}" fill="none" class="pv-arc" style="stroke:${tint(k, r)}" stroke-dasharray="${(C * f).toFixed(1)} 999" transform="rotate(135 50 50)"/>` +
    `<text x="50" y="54" class="pv-gtext">${esc(r.text)}<tspan font-size="9" opacity=".6"> ${esc(r.unit)}</tspan></text></svg>` +
    `<div class="pv-label">${METRICS[k].label}</div>${sub(r.sub)}</div>`;
});

registerPreview('chart', (w, c) => {
  const o = w.options || {}, x = feedData(c);
  let keys = (Array.isArray(o.metrics) ? o.metrics : []).map(keyOf).filter((k) => k in METRICS);
  keys = [...new Set(keys)];
  if (!keys.length) keys = ['cpu'];
  const floor = (Number(o.netMinKBps) || 0) * 1000, one = keys.length === 1;
  const title = one ? METRICS[keys[0]].name : keys.every((k) => ['net', 'down', 'up'].includes(k)) ? 'Network' : keys.map((k) => METRICS[k].name).join(' \u00b7 ');
  const lines = keys.map((k) => spark(series(k, c, x, floor).vals, COLORS[METRICS[k].c], 200, 80)).map((s) => `<div style="position:absolute;inset:0">${s}</div>`).join('');
  const readout = one
    ? (() => { const r = reading(keys[0], c.state, x); return `<div style="display:flex;align-items:baseline;gap:8px"><b class="pv-big" style="font-size:min(22cqh,10cqw);color:${tint(keys[0], r)}">${esc(r.text)}<span class="pv-unit">${esc(r.unit)}</span></b>${sub(r.sub)}</div>`; })()
    : `<div style="display:flex;gap:12px;font-weight:700;font-size:min(10cqh,5cqw)">${keys.map((k) => { const r = reading(k, c.state, x); return `<span style="color:${COLORS[METRICS[k].c]}">${esc(METRICS[k].label)} ${esc(r.text)} ${esc(r.unit)}</span>`; }).join('')}</div>`;
  return wrap(`${label(title)}${readout}<div style="position:relative;flex:1;min-height:0;margin-top:1cqh;border-bottom:1px solid color-mix(in srgb,var(--pv-fg) 20%,transparent)">${lines}</div>`);
});

registerPreview('meters', (_w, c) => {
  const s = c.state, x = feedData(c), rows = [];
  if (s?.ram?.total) rows.push(row('RAM', `${(s.ram.used / GB).toFixed(1)} / ${Math.round(s.ram.total / GB)} GB`, (s.ram.used / s.ram.total) * 100, COLORS[2]));
  if (x?.swap?.total) rows.push(row('SWAP', `${(x.swap.used / GB).toFixed(1)} / ${(x.swap.total / GB).toFixed(1)} GB`, (x.swap.used / x.swap.total) * 100, COLORS[3]));
  const g = x?.gpus?.[0], m = gpuMem(g);
  if (m) rows.push(row(`${m.label === 'VRAM' ? 'VRAM' : 'GPU'} \u00b7 ${shortGpu(g.name)}`, `${gbText(m.used)} / ${gbText(m.total)} GB`, (m.used / m.total) * 100, COLORS[1]));
  for (const d of s?.disks ?? []) rows.push(row(d.mount === '/' ? 'DISK' : d.name, `${d.percent.toFixed(0)}%`, d.percent, '#94a3b8'));
  const up = s ? Math.floor(s.uptime_s / 3600) : null;
  return wrap(`<div style="display:flex;justify-content:space-between">${label('Memory')}${label(up == null ? '' : `Up ${Math.floor(up / 24) ? `${Math.floor(up / 24)}d ${up % 24}h` : `${up}h ${Math.floor(s.uptime_s / 60) % 60}m`}`)}</div><div style="flex:1;min-height:0;overflow:hidden;margin-top:1cqh">${rows.join('')}</div>`);
});

registerPreview('gpu', (w, c) => {
  const x = feedData(c), i = Math.min(3, Number(w.options?.adapter) || 0), g = x?.gpus?.[i];
  if (!g) return empty(!x ? 'Waiting\u2026' : i ? 'No second GPU' : 'No GPU data');
  const rows = [], m = gpuMem(g);
  if (m) rows.push(row(m.label, `${gbText(m.used)} / ${gbText(m.total)} GB`, (m.used / m.total) * 100, COLORS[1]));
  if (!g.integrated && g.shared_total > 0 && g.shared_used != null) rows.push(row('Shared memory', `${gbText(g.shared_used)} GB`, (g.shared_used / g.shared_total) * 100, '#64748b'));
  if (num(g.power) != null) rows.push(row('Power', g.power_limit ? `${g.power.toFixed(0)} / ${g.power_limit.toFixed(0)} W` : `${g.power.toFixed(0)} W`, (g.power / (g.power_limit || 100)) * 100, COLORS[3]));
  const hot = Math.max(num(g.temp) ?? -1, num(g.hot_spot) ?? -1);
  if (hot >= 0) { const mx = g.hot_spot != null ? 110 : 100; rows.push(row('Temperature', `${hot.toFixed(0)} / ${mx}\u00b0C`, (hot / mx) * 100, hot > mx - 15 ? WARN : COLORS[1])); }
  const chips = [num(g.clock) != null ? `Core ${g.clock.toFixed(0)} MHz` : null, num(g.mem_clock) != null ? `Memory ${g.mem_clock.toFixed(0)} MHz` : null, fan(g), g.driver ? `Driver ${g.driver}` : null, g.source].filter(Boolean);
  const vendor = { nvidia: 'NVIDIA', amd: 'AMD', intel: 'Intel', apple: 'Apple' }[g.vendor] || 'GPU';
  return wrap(`<div style="display:flex;justify-content:space-between">${label(vendor + (g.integrated ? ' \u00b7 iGPU' : ''))}${label(shortGpu(g.name))}</div>` +
    `<div class="pv-big" style="font-size:min(20cqh,12cqw);color:${COLORS[1]}">${num(g.util) != null ? g.util.toFixed(0) : '\u2014'}<span class="pv-unit">% load</span></div>` +
    `<div style="flex:1;min-height:0;overflow:hidden">${rows.join('')}</div>` +
    `<div style="display:flex;gap:4px;flex-wrap:wrap;font-size:min(8cqh,4cqw);opacity:.8">${chips.map((t) => `<span style="padding:1px 6px;border-radius:99px;background:color-mix(in srgb,var(--pv-fg) 12%,transparent)">${esc(t)}</span>`).join('')}</div>`);
});

const memText = (mb) => (mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${mb.toFixed(0)} MB`);
const procRows = (w, c, byMem, big) => {
  const f = c.feed(c.feedIds[0]);
  if (!f) return empty('Measuring\u2026');
  if (!f.ok) return `<div class="pv-center pv-sub bad">${esc(f.error || 'error')}</div>`;
  const gs = [...(f.data.groups || [])].sort((a, b) => (byMem ? b.mem_mb - a.mem_mb : b.cpu - a.cpu));
  const max = Math.max(0.1, ...gs.map((g) => (byMem ? g.mem_mb : g.cpu)));
  const items = gs.slice(0, big ? 24 : 12).map((g) => {
    const name = g.title + (g.count > 1 ? ` \u00d7${g.count}` : ''), v = byMem ? memText(g.mem_mb) : `${g.cpu.toFixed(1)}%`;
    return big
      ? `<div style="margin-bottom:1cqh;font-size:min(7cqh,3cqw)"><div style="display:flex;justify-content:space-between"><span>${esc(name)}${g.locked ? ' \u00b7 locked' : ''}</span><b>${esc(v)}</b></div>${bar(((byMem ? g.mem_mb : g.cpu) / max) * 100, '#f472b6')}</div>`
      : `<div style="display:flex;justify-content:space-between;font-size:min(10cqh,5cqw);padding:.5cqh 0"><span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(name)}</span><b>${esc(v)}</b></div>`;
  });
  return items.join('');
};
registerPreview('topprocs', (w, c) => {
  const byMem = w.options?.sort === 'mem', s = c.state;
  const t = byMem ? `Top memory${s?.ram?.total ? ` (${((s.ram.used / s.ram.total) * 100).toFixed(0)}%)` : ''}` : `Top CPU${s ? ` (${s.cpu.total.toFixed(0)}%)` : ''}`;
  return wrap(`${label(t)}<div style="flex:1;min-height:0;overflow:hidden">${procRows(w, c, byMem, false)}</div>`);
});
registerPreview('processes', (w, c) => {
  const f = c.feed(c.feedIds[0]), d = f?.ok ? f.data : null;
  return wrap(`<div style="display:flex;justify-content:space-between">${label('Processes')}${label(d ? `${d.total} processes \u00b7 ${d.group_count} apps${w.options?.allowKill === false ? '' : ' \u00b7 tap to end'}` : '')}</div>` +
    `<div style="flex:1;min-height:0;overflow:hidden;column-count:2;column-gap:3cqw;margin-top:1cqh">${procRows(w, c, false, true)}</div>`);
});

registerPreview('docker', (w, c) => {
  const o = w.options || {}, f = c.feed(c.feedIds[0]), title = o.title || 'Docker';
  if (!f) return wrap(`${label(title)}${empty('Loading\u2026')}`);
  if (!f.ok) return wrap(`${label(title)}<div class="pv-center pv-sub bad">${esc(f.error || 'error')}</div>`);
  if (!f.data.available) return wrap(`${label(title)}${empty(f.data.error || 'Docker is not running')}`);
  const flt = String(o.filter || '').toLowerCase();
  const matched = (f.data.containers || []).filter((k) => !flt || k.name.toLowerCase().includes(flt) || (k.project || '').toLowerCase().includes(flt));
  const items = o.stopped === false ? matched.filter((k) => k.state === 'running') : matched;
  const tone = (k) => (k.health === 'unhealthy' ? ERR : k.state === 'running' ? (k.health === 'starting' ? WARN : OK) : k.state === 'restarting' || k.state === 'paused' ? WARN : '#7b8494');
  const rows = items.map((k) => `<div style="display:flex;align-items:center;gap:6px;font-size:min(9cqh,4.5cqw);padding:.7cqh 0"><i style="width:.6em;height:.6em;border-radius:50%;background:${tone(k)}"></i>` +
    `<span style="flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(k.name)} ${small(`${k.project ? `${k.project} \u00b7 ` : ''}${String(k.image).split('@')[0]}`)}</span>` +
    `<b>${esc(k.state === 'running' ? (k.cpu != null ? `${k.cpu.toFixed(1)}%${k.mem ? ` \u00b7 ${k.mem}` : ''}` : k.status) : String(k.status).replace(/ ago$/, ''))}</b></div>`);
  const running = items.filter((k) => k.state === 'running').length;
  return wrap(`<div style="display:flex;justify-content:space-between">${label(title)}${label(`${running}/${matched.length}`)}</div><div style="flex:1;min-height:0;overflow:hidden">${rows.join('') || empty('No containers')}</div>`);
});

registerPreview('apps', (w, c) => {
  const o = w.options || {}, f = c.feed(c.feedIds[0]);
  if (!f?.ok) return wrap(`${label(o.title || 'Apps')}${empty(f ? f.error || 'error' : 'Loading\u2026')}`);
  const pins = String(o.pinned || '').split(',').map((s) => s.trim().toLowerCase()).filter(Boolean);
  const rank = (a) => { const i = pins.indexOf(a.name.toLowerCase()); return i < 0 ? pins.length : i; };
  const apps = [...(f.data.apps || [])].sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name));
  const tiles = apps.slice(0, 40).map((a) => `<div style="width:25%;text-align:center;font-size:min(7cqh,3.2cqw);overflow:hidden;padding:.5cqh"><div style="margin:auto;width:2.2em;height:2.2em;border-radius:50%;background:${COLORS[a.name.length % 4]};color:#fff;line-height:2.2em;font-weight:700">${esc(a.name.slice(0, 1).toUpperCase())}</div><div style="opacity:.7;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${esc(a.name)}</div></div>`);
  return wrap(`<div style="display:flex;justify-content:space-between">${label(o.title || 'Apps')}${label(String(apps.length))}</div><div style="flex:1;min-height:0;overflow:hidden;display:flex;flex-wrap:wrap;align-content:flex-start">${tiles.join('')}</div>`);
});

registerPreview('batteries', (w, c) => {
  const o = w.options || {}, f = c.feed(c.feedIds[0]), low = Number(o.low) || 20;
  if (!f?.ok) return wrap(`${label(o.title || 'Batteries')}${empty(f ? f.error || 'error' : 'Loading\u2026')}`);
  const ds = f.data.devices || [];
  const rows = ds.map((d) => `<div style="display:grid;grid-template-columns:2.2em 1fr 3fr 3.4em;gap:6px;align-items:center;font-size:min(10cqh,4.5cqw);padding:.6cqh 0"><span style="opacity:.6">${esc(d.kind)}</span><span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(d.name)}</span>${bar(d.level, d.level <= low ? ERR : d.level <= low * 2 ? WARN : OK)}<b style="text-align:right">${d.charging ? '+ ' : ''}${d.level}%</b></div>`);
  return wrap(`${label(o.title || 'Batteries')}${rows.join('') || empty('No wireless devices report a battery level')}`);
});

const dur = (s) => { const m = Math.floor(s / 60); return m === 0 ? (s ? '< 1 min' : '0 min') : m < 60 ? `${m} min` : `${Math.floor(m / 60)} h ${m % 60} min`; };
registerPreview('computer-time', (w, c) => {
  const o = w.options || {}, f = c.feed(c.feedIds[0]);
  if (!f?.ok) return wrap(`${label('Computer time')}${empty(f ? f.error || 'error' : 'Loading\u2026')}`);
  const d = f.data;
  if (!d.supported) return wrap(`${label('Computer time')}${empty('Computer time is available on Windows')}`);
  if (!d.enabled) return wrap(`${label('Computer time')}${empty('Tap on the phone to start recording app time')}`);
  const p = o.period === 'week' ? d.week : d.today, max = Math.max(1, p.apps[0]?.sec ?? 1);
  const rows = p.apps.slice(0, Number(o.count) || 5).map((a) => `<div style="font-size:min(9cqh,4.5cqw);margin-bottom:.8cqh"><div style="display:flex;justify-content:space-between"><span>${esc(a.name)}</span><span style="opacity:.7">${dur(a.sec)}</span></div>${bar((a.sec / max) * 100, COLORS[0])}</div>`);
  return wrap(`${label(o.period === 'week' ? 'Computer time \u00b7 last 7 days' : 'Computer time \u00b7 today')}<div class="pv-big" style="font-size:min(16cqh,8cqw)">${dur(p.sec)}</div><div style="flex:1;min-height:0;overflow:hidden">${rows.join('')}</div>`);
});

registerPreview('chargecare', () => wrap(`${label('Battery care')}${empty('Battery level is not available to this panel')}`));
