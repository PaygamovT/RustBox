// Previews of the "ai-code" group (AI & code): quotas, codexbar, quotaring, sessions, github, gitea,
// github-stars, llama-swap, hermes-office. Feeds: quotas:.., ai-sessions, github:.., gitea:.., stars:..,
// llama-swap:.., hermes-office (see crates/agent/src/providers/ai_code.rs).
import { registerPreview } from '/editor/render.js';

const WARN = '#ff9f43', ERR = '#ff5c5c', OK = '#4cd97a';
const muted = 'opacity:.6';
const feedData = (c) => { const f = c.feed(c.feedIds[0]); return f && f.ok ? f.data : null; };
const msg = (c, text, cls = 'pv-sub') => `<div class="pv-center ${cls}">${c.esc(text)}</div>`;
const sevColor = (s) => (s === 'critical' ? ERR : s === 'warning' ? WARN : 'var(--pv-accent)');
const span = (ms) => {
  const m = Math.max(0, Math.floor(ms / 60000));
  if (m < 1) return '<1m';
  if (m < 60) return `${m}m`;
  if (m < 1440) return `${Math.floor(m / 60)}h ${m % 60}m`;
  return `${Math.floor(m / 1440)}d ${Math.floor((m % 1440) / 60)}h`;
};
const count = (n) => (n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e4 ? `${Math.round(n / 1e3)}k` : n >= 1e3 ? `${(n / 1e3).toFixed(1)}k` : String(Math.round(n)));
const ago = (t) => { const s = Math.max(0, (Date.now() - t) / 1000); return s < 60 ? `${Math.floor(s)}s` : s < 3600 ? `${Math.floor(s / 60)}m` : s < 86400 ? `${Math.floor(s / 3600)}h` : `${Math.floor(s / 86400)}d`; };
const bar = (pct, sev, tick) => `<div style="position:relative;height:6px;border-radius:3px;background:color-mix(in srgb,var(--pv-fg) 16%,transparent)">
  <i style="display:block;height:100%;width:${Math.min(100, pct)}%;border-radius:3px;background:${sevColor(sev)}"></i>
  ${tick == null ? '' : `<b style="position:absolute;top:-3px;bottom:-3px;width:2px;left:${(tick * 100).toFixed(1)}%;background:var(--pv-fg);opacity:.85"></b>`}</div>`;
const elapsed = (l) => (l.resets_at && l.window_s ? Math.min(1, Math.max(0, (Date.now() - (l.resets_at - l.window_s * 1000)) / (l.window_s * 1000))) : null);

function selected(w, d) {
  const want = Array.isArray(w.options.providers) ? w.options.providers : [];
  const cards = d.providers || [];
  return want.length ? want.map((id) => cards.find((c) => c.id === id)).filter(Boolean) : cards;
}

function card(c, session) {
  const limits = c.limits || [];
  const rows = limits.map((l) => {
    const left = l.resets_at && l.resets_at > Date.now() ? `resets in ${span(l.resets_at - Date.now())}` : (l.desc || '');
    return `<div style="margin-top:6px"><div style="display:flex;justify-content:space-between;font-size:11px"><span style="${muted}">${l.label}</span><b style="color:${sevColor(l.severity)}">${Math.round(l.percent)}%</b></div>
      ${bar(l.percent, l.severity, elapsed(l))}<div style="font-size:10px;${muted}">${left}</div></div>`;
  }).join('');
  const body = limits.length ? rows : `<div style="margin-top:8px;font-size:11px;color:${WARN}">${c.error || 'No data'}</div>`;
  const sess = session && session.model ? `<div style="font-size:10px;${muted}">${[session.model, session.folder].filter(Boolean).join(' · ')}</div>` : '';
  return `<div style="flex:1;min-width:130px;padding:8px;border-radius:8px;background:color-mix(in srgb,var(--pv-fg) 7%,transparent)">
    <div style="display:flex;justify-content:space-between;font-size:13px"><b>${c.name}</b><span style="font-size:10px;${muted}">${c.plan || ''}</span></div>${body}
    ${c.extra ? `<div style="font-size:10px;${muted}">${c.extra}</div>` : ''}${sess}
    ${c.error && limits.length ? `<div style="font-size:10px;color:${WARN}">stale: ${c.error}</div>` : ''}</div>`;
}

const quotaPreview = (w, c) => {
  const d = feedData(c);
  if (!d) return msg(c, c.feed(c.feedIds[0])?.error || 'waiting for quotas...');
  const cards = selected(w, d);
  if (!cards.length) return msg(c, 'Pick at least one provider');
  const size = Number(w.options.pageSize ?? 2);
  const shown = size > 0 ? cards.slice(0, size) : cards;
  const more = cards.length - shown.length;
  if (w.options.layout === 'list') {
    return `<div style="display:flex;flex-direction:column;gap:6px;justify-content:center;flex:1">${cards.map((p) => {
      const l = (p.limits || [])[0];
      return `<div style="display:grid;grid-template-columns:30% 1fr 12%;gap:6px;align-items:center;font-size:12px"><b>${p.name}</b>
        ${l ? bar(l.percent, l.severity, elapsed(l)) : `<span style="color:${WARN}">${p.error || ''}</span>`}<b style="text-align:right">${l ? Math.round(l.percent) + '%' : ''}</b></div>`;
    }).join('')}</div>`;
  }
  const sess = w.options.sessionDetails === false ? null : d.codex_session;
  return `<div style="display:flex;gap:8px;flex-wrap:wrap;flex:1;align-content:center">${shown.map((p) => card(p, p.id === 'codex' ? sess : null)).join('')}</div>
    ${more > 0 ? `<div class="pv-sub" style="text-align:center">+${more} more (rotates on the phone)</div>` : ''}`;
};
registerPreview('quotas', quotaPreview);
registerPreview('codexbar', quotaPreview);

registerPreview('quotaring', (w, c) => {
  const d = feedData(c);
  if (!d) return msg(c, c.feed(c.feedIds[0])?.error || 'waiting...');
  const p = (d.providers || []).find((x) => x.id === (w.options.provider || 'claude'));
  const l = p && (p.limits || [])[Number(w.options.limit || 0)];
  if (!l) return msg(c, (p && p.error) || 'No data', 'pv-sub bad');
  const r = 40, circ = 2 * Math.PI * r, dash = (Math.min(100, l.percent) / 100) * circ, e = elapsed(l);
  const tick = e == null ? '' : `<line x1="50" y1="${50 - r - 6}" x2="50" y2="${50 - r + 6}" stroke="var(--pv-fg)" stroke-width="2" transform="rotate(${e * 360} 50 50)"/>`;
  return `<svg viewBox="0 0 100 100" style="flex:1;min-height:0"><circle cx="50" cy="50" r="${r}" class="pv-track"/>
    <circle cx="50" cy="50" r="${r}" fill="none" stroke="${sevColor(l.severity)}" stroke-width="9" stroke-linecap="round" stroke-dasharray="${dash} ${circ}" transform="rotate(-90 50 50)"/>${tick}
    <text x="50" y="56" class="pv-gtext">${Math.round(l.percent)}%</text></svg>
    <div class="pv-sub" style="text-align:center">${p.name} · ${l.label}</div>`;
});

registerPreview('sessions', (w, c) => {
  const d = feedData(c);
  if (!d) return msg(c, c.feed(c.feedIds[0])?.error || 'waiting for sessions...');
  const list = d.sessions || [];
  if (!list.length) return w.options.autoHide ? '' : msg(c, 'No AI sessions running');
  const col = { working: OK, waiting: WARN, idle: 'var(--pv-fg)' };
  const grid = w.options.layout !== 'list';
  return `<div style="display:${grid ? 'grid' : 'flex'};grid-template-columns:repeat(auto-fill,minmax(150px,1fr));flex-direction:column;gap:6px;flex:1;align-content:start">${list.map((s) => `
    <div style="padding:6px 8px;border-radius:8px;background:color-mix(in srgb,var(--pv-fg) 7%,transparent);font-size:12px">
      <span style="display:inline-block;width:9px;height:9px;border-radius:50%;margin-right:6px;background:${col[s.state] || col.idle};${s.state === 'idle' ? 'opacity:.5' : ''}"></span><b>${c.esc(s.title)}</b>
      <div style="font-size:10px;${muted}">${s.agent} · ${s.state} · ${ago(s.updated)}${s.branch ? ' · ' + c.esc(s.branch) : ''}</div></div>`).join('')}</div>`;
});

const ciDot = (ci) => { const col = ci === 'SUCCESS' ? OK : ci === 'FAILURE' || ci === 'ERROR' ? ERR : ci ? WARN : null; return col ? `<i style="display:inline-block;width:8px;height:8px;border-radius:50%;background:${col};margin-right:5px"></i>` : ''; };
function forge(name) {
  return (w, c) => {
    if (!c.feedIds.length) return msg(c, name === 'Gitea' ? 'Set the server address and token secret' : 'Set the token secret');
    const f = c.feed(c.feedIds[0]);
    if (!f) return msg(c, 'waiting...');
    if (!f.ok) return msg(c, f.error || 'error', 'pv-sub bad');
    const d = f.data;
    const sec = (title, rows, fn) => (rows && rows.length ? `<div style="font-size:11px;font-weight:700;${muted};margin-top:6px">${title} (${rows.length})</div>${rows.slice(0, 5).map(fn).join('')}` : '');
    const line = (p) => `<div style="font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${ciDot(p.ci)}<b style="color:var(--pv-accent)">${c.esc((p.repo || '').split('/').pop())}${p.number ? '#' + p.number : ''}</b> ${c.esc(p.title)}</div>`;
    const html = sec('Review requests', d.review_requests, line) + sec('Your pull requests', d.my_prs, line)
      + (w.options.notifications ? sec('Notifications', d.notes, line) : '');
    return `<div style="display:flex;justify-content:space-between"><b>${name} <span style="font-weight:400;${muted}">${c.esc(d.user || '')}</span></b><b style="color:var(--pv-accent)">${d.notifications ? d.notifications + ' unread' : ''}</b></div>${html || '<div class="pv-sub">Nothing waiting for you</div>'}`;
  };
}
registerPreview('github', forge('GitHub'));
registerPreview('gitea', forge('Gitea'));

registerPreview('github-stars', (w, c) => {
  if (!c.feedIds.length) return msg(c, 'Add repositories (owner/name)');
  const d = feedData(c);
  if (!d) return msg(c, c.feed(c.feedIds[0])?.error || 'waiting...');
  const delta = (n) => (n > 0 ? `+${n}` : String(n));
  return `<div style="display:flex;flex-direction:column;justify-content:center;flex:1;gap:6px">${(d.repos || []).map((r) => `
    <div style="display:flex;justify-content:space-between;align-items:baseline;font-size:13px"><b>${c.esc(r.repo)}</b>
      <span><b style="color:var(--pv-accent);font-size:16px">${r.stars == null ? '-' : r.stars.toLocaleString()}</b>
      ${w.options.changes !== false && r.day != null ? `<span style="font-size:10px;color:${r.day >= 0 ? OK : ERR}"> ${delta(r.day)} today</span>` : ''}
      ${r.error ? `<span style="font-size:10px;color:${WARN}"> ${r.error}</span>` : ''}</span></div>`).join('')}</div>`;
});

registerPreview('llama-swap', (w, c) => {
  const d = feedData(c);
  if (!d) return msg(c, c.feed(c.feedIds[0])?.error || 'waiting...');
  const row = (k, v) => `<div style="display:flex;justify-content:space-between;font-size:12px"><span style="${muted}">${k}</span><b>${v ?? '-'}</b></div>`;
  return `<div style="display:flex;justify-content:space-between"><b><i style="display:inline-block;width:9px;height:9px;border-radius:50%;margin-right:6px;background:${d.connected ? OK : WARN}"></i>llama-swap</b><span style="font-size:10px;${muted}">${d.version || ''}</span></div>
    ${d.connected ? `<div style="font-size:11px;font-weight:700;${muted};margin:6px 0 2px">Loaded models</div>
    ${(d.loaded || []).map((m) => `<div style="font-size:12px;padding:2px 8px;border-radius:9px;background:color-mix(in srgb,var(--pv-fg) 8%,transparent);margin-bottom:3px">${c.esc(m)}</div>`).join('') || `<div class="pv-sub">none loaded</div>`}
    ${row('Requests today', d.today_requests)}${row('Tokens in / out', d.today_input == null ? null : `${count(d.today_input)} / ${count(d.today_output)}`)}
    ${row('Speed', d.gen_tps ? d.gen_tps.toFixed(1) + ' tok/s' : null)}${row('Last request', d.last_request ? ago(d.last_request) + ' ago' : null)}` : msg(c, d.error || 'offline')}`;
});

registerPreview('hermes-office', (w, c) => {
  const d = feedData(c);
  if (!d) return msg(c, c.feed(c.feedIds[0])?.error || 'waiting...');
  const show = w.options.show || 'both';
  const col = { busy: OK, idle: 'var(--pv-accent)', offline: 'var(--pv-fg)' };
  const want = Array.isArray(w.options.boards) ? w.options.boards.map((b) => b.toLowerCase()) : [];
  const boards = (d.boards || []).filter((b) => !want.length || want.includes(b.slug.toLowerCase()) || want.includes(String(b.name).toLowerCase()));
  const agents = show === 'kanban' ? '' : `<div style="flex:1"><div style="font-size:11px;font-weight:700;${muted}">Agents</div>${(d.agents || []).map((a) => `
    <div style="font-size:12px"><i style="display:inline-block;width:8px;height:8px;border-radius:50%;margin-right:6px;background:${col[a.status] || col.idle}"></i>${c.esc(a.name)} <span style="font-size:10px;${muted}">${a.status}${a.last_active ? ' · ' + ago(a.last_active) : ''}</span></div>`).join('') || '<div class="pv-sub">No profiles</div>'}</div>`;
  const kan = show === 'agents' ? '' : `<div style="flex:1"><div style="font-size:11px;font-weight:700;${muted}">Kanban boards</div>${boards.map((b) => `<div style="font-size:12px">${c.esc((b.icon ? b.icon + ' ' : '') + b.name)}</div>`).join('') || '<div class="pv-sub">No boards</div>'}</div>`;
  return `<div style="display:flex;justify-content:space-between"><b>Hermes</b><span style="font-size:10px;${muted}">gateway ${d.online ? 'online' : 'offline'}</span></div><div style="display:flex;gap:12px;margin-top:6px">${agents}${kan}</div>`;
});
