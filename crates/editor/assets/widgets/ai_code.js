// Previews of the "ai-code" group (AI & code): quotas, codexbar, quotaring, sessions, github, gitea,
// github-stars, llama-swap, hermes-office. Feeds: quotas:.., ai-sessions, github:.., gitea:.., stars:..,
// llama-swap:.., hermes-office (see crates/agent/src/providers/ai_code.rs).
import { t, currentLang } from '/editor/i18n.js';
import { registerPreview, esc } from '/editor/render.js';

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
  const fixed = { 'codex-quota': 'codex', 'claude-quota': 'claude' }[w.type];
  if (fixed) return (d.providers || []).filter(c => c.id === fixed);
  const want = Array.isArray(w.options.providers) ? w.options.providers : [];
  const cards = d.providers || [];
  return want.length ? want.map((id) => cards.find((c) => c.id === id)).filter(Boolean) : cards;
}

// Use the plan windows even when the provider returns model-specific quotas first.
function planWindows(limits) {
  const find = (seconds, name) => limits.find(l => l.window_s === seconds && l.label === name)
    ?? limits.find(l => l.window_s === seconds && !l.label?.includes('·'));
  return [find(18000, '5-hour'), find(604800, 'Weekly')];
}
function limitLabel(l) {
  const label = l?.label || '';
  if(l?.window_s === 18000 || ['5-hour','5-hour session'].includes(label)) return t('p.quota.hours');
  if(label.startsWith('Weekly · ')) return `${t('p.quota.week')} · ${label.slice('Weekly · '.length)}`;
  if(label === 'Weekly' || l?.window_s === 604800) return t('p.quota.week');
  return ({'Monthly spend':t('p.quota.monthly'),Session:t('p.quota.session'),Limit:t('p.quota.limit'),'':t('p.quota.limit')})[label] ?? label;
}
function statusKey(error) {
  const e = (error || '').toLowerCase();
  if(e.includes('429')) return 'p.quota.rate_limited';
  if(['sign-in','signed in','401','403'].some(s=>e.includes(s))) return 'p.quota.sign_in';
  if(e.includes('not supported') || e.includes('unknown provider')) return 'p.quota.unsupported';
  if(e.includes('waiting') || e.includes('loading')) return 'p.quota.waiting';
  if(!e || e.includes('no data') || e.includes('no codex rate-limit data')) return 'p.quota.no_data';
  return 'p.quota.unavailable';
}
const remaining = l => Number.isFinite(l?.percent) ? Math.round(Math.max(0, Math.min(100, 100 - l.percent))) : null;
function reset(l) {
  if (!(l?.resets_at > Date.now())) return '';
  let time = span(l.resets_at - Date.now()).replace(/ 0[hm]$/, '');
  if (currentLang() === 'ru') time = time.replace('h', ' ч').replace('m', ' мин').replace('d', ' д');
  return esc(t('p.quota.reset', { time }));
}
function arcs(pair, showReset) {
  const half = (l, upper) => {
    const r = upper ? 82 : 100, y = upper ? 90 : 108, dir = upper ? -1 : 1;
    const path = `M ${110 - r} ${y} a ${r} ${r} 0 0 ${upper ? 1 : 0} ${2 * r} 0`;
    const color = ['critical', 'warning'].includes(l?.severity) ? sevColor(l.severity) : 'var(--provider)';
    const pct = remaining(l), f = l ? elapsed(l) : null;
    const marker = f == null ? '' : `<path d="M ${110 - r - 7} ${y} h 14" stroke="currentColor" stroke-width="1.4"
      transform="rotate(${-dir * 180 * (1 - f)} 110 ${y})"/>`;
    return `<g fill="none" stroke-width="9" stroke-linecap="round">
      <path d="${path}" stroke="currentColor" opacity=".13"/>
      ${pct === null ? '' : `<path d="${path}" stroke="${color}" pathLength="100" stroke-dasharray="${pct} 101"/>`}</g>${marker}
      <text class="quota-window-label" x="110" y="${y + dir * r * .7}" font-size="12" opacity=".72">${esc(t(upper ? 'p.quota.hours' : 'p.quota.week'))}</text>
      <text x="110" y="${y + dir * r * (showReset ? .395 : .26)}" font-size="${r * (showReset ? .37 : .47)}" font-weight="600" fill="${pct !== null && pct <= 10 ? color : 'currentColor'}">${pct === null ? '—' : `${pct}%`}</text>
      ${showReset ? `<text class="quota-reset" x="110" y="${y + dir * r * .09}" font-size="10" opacity=".72">${reset(l)}</text>` : ''}`;
  };
  return `<svg class="quota-arcs" viewBox="0 0 220 216" text-anchor="middle" dominant-baseline="central" fill="currentColor">
    ${half(pair[0], true)}${half(pair[1], false)}</svg>`;
}
function originalRings(limits, showReset) {
  return `<div class="quota-original-rings">${limits.map(l => {
    const used = Math.max(0, Math.min(100, Number(l.percent) || 0));
    const elapsedTime = elapsed(l);
    const tint = ['critical', 'warning'].includes(l.severity) ? sevColor(l.severity) : 'var(--provider)';
    const label = limitLabel(l);
    return `<div class="quota-original-ring">
      <svg viewBox="0 0 100 100" fill="none">
        <circle cx="50" cy="50" r="39" stroke="currentColor" opacity=".13" stroke-width="9"/>
        <circle cx="50" cy="50" r="39" stroke="${tint}" stroke-width="9" pathLength="100" stroke-dasharray="${used} 100" transform="rotate(-90 50 50)" stroke-linecap="round"/>
        ${elapsedTime == null ? '' : `<path d="M50 2v13" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" transform="rotate(${elapsedTime * 360} 50 50)"/>`}
        <text x="50" y="57" text-anchor="middle" fill="currentColor" font-size="23" font-weight="600">${Math.round(used)}%</text>
      </svg>
      <b>${esc(label)}</b><small>${remaining(l) ?? '—'}${remaining(l) === null ? '' : '%'} ${esc(t('p.quota.left').toLowerCase())}</small>
      ${showReset ? `<small>${reset(l)}</small>` : ''}
    </div>`;
  }).join('')}</div>`;
}
function card(c, session, showExtra, showReset, compact, rings) {
  const limits = c.limits || [], planned = planWindows(limits);
  const primary = ['claude','codex'].includes(c.id);
  const pair = planned.every(Boolean) || primary && (!limits.length || planned.some(Boolean)) ? planned : null;
  const accent = c.id === 'claude' ? '#ff9972' : c.id === 'codex' ? '#67c9ff' : 'var(--pv-accent)';
  const rows = rings ? '' : limits.filter(l => !pair?.includes(l) && (!pair || showExtra)).map(l => {
    const label = esc(limitLabel(l));
    if (pair) return `<small>${label} · ${remaining(l)}%</small>`;
    const left = remaining(l), tick = elapsed(l);
    return `<div>${label} · ${left}%${bar(left, l.severity, tick == null ? null : 1 - tick)}
      ${showReset ? `<small>${reset(l) || esc(l.desc || '')}</small>` : ''}</div>`;
  }).join('');
  const readingLabel = rings ? t('p.quota.used') : t('p.quota.left');
  const info = [!compact && c.plan, (limits.length || pair || rings) && readingLabel].filter(Boolean).join(' · ');
  const details = [session?.model, session?.folder];
  if (session?.context_window > 0 && Number.isFinite(session.context_used)) details.push(`ctx ${count(session.context_used)} / ${count(session.context_window)}`);
  const warning = c.error || !limits.length ? (limits.length ? `${t('p.quota.stale')} · ${t(statusKey(c.error))}` : t(statusKey(c.error))) : '';
  const notice = !limits.length && (rings || !pair);
  return `<section class="quota" style="--provider:${accent}">
    <div class="quota-head"><b>${esc(c.name)}</b><small>${esc(info)}</small></div>
    ${notice ? `<div class="quota-empty">${esc(warning)}</div>` : rings && limits.length ? originalRings(showExtra ? limits : planned.filter(Boolean).length === 2 ? planned : limits.slice(0, 2), showReset) : pair ? arcs(pair, showReset) : ''}<div class="quota-extra">${rows}</div>
    ${warning && !notice ? `<small class="quota-warning${limits.length ? ' stale' : ''}" title="${esc(warning)}" style="color:${WARN}"><span>${esc(warning)}</span><span class="short">${esc(t('p.quota.stale'))}</span></small>` : ''}
    ${c.extra && showExtra ? `<small class="quota-secondary">${esc(c.extra)}</small>` : ''}
    ${session ? `<small class="quota-secondary">${esc(details.filter(Boolean).join(' · '))}</small>` : ''}
  </section>`;
}

const quotaPreview = (w, c) => {
  const data = feedData(c);
  const ids = w.type === 'claude-quota' ? ['claude'] : w.type === 'codex-quota' ? ['codex'] : w.options.providers ?? [];
  const d = data || {providers:ids.map(id=>({id,name:({claude:'Claude',codex:'Codex'})[id]||id,limits:[],error:c.feed(c.feedIds[0])?.error||'Loading...'}))};
  const cards = selected(w, d);
  if (!cards.length) return msg(c, t('p.quota.pick'));
  const tiny = w.w <= 2 && w.h <= 2;
  const size = tiny ? 1 : Number(w.options.pageSize ?? 2);
  const rotation = w.options.rotate !== false;
  const interval = Math.max(2, Number(w.options.rotateInterval) || 8);
  const first = tiny && rotation ? Math.floor(Date.now() / (1000 * interval)) % cards.length : 0;
  const shown = size > 0 ? cards.slice(first, first + size) : cards;
  const more = cards.length - shown.length;
  const single = ['codex-quota', 'claude-quota'].includes(w.type);
  const sess = !tiny && (w.options.sessionDetails ?? !single) ? d.codex_session : null;
  const compact = tiny || (single && (w.h <= 2 || w.w <= 2));
  const showExtra = (w.options.showExtra ?? !single) && !compact;
  const showReset = (w.options.showReset ?? true) && !compact;
  const render = p => card(p, p.id === 'codex' ? sess : null, showExtra, showReset, compact, w.options.gaugeStyle === 'rings');
  if (w.options.layout === 'list') {
    return `<div class="quota-list-scroll${compact ? ' compact-quota' : ''}">${cards.map(render).join('')}</div>`;
  }
  const body = `<div class="quotas${compact ? ' compact-quota' : ''}">${shown.map(render).join('')}</div>`;
  if (tiny && cards.length > 1) {
    return `<div class="quota-stack">${body}<div class="quota-pages">${cards.map((_, i) =>
      `<i class="${i === first ? 'active' : ''}"></i>`).join('')}</div></div>`;
  }
  if (more > 0) {
    const pages = Math.ceil(cards.length / size);
    return `<div class="quota-stack">${body}<div class="quota-pages">${Array.from({length:pages},(_,i)=>`<i class="${i===0?'active':''}"></i>`).join('')}</div></div>`;
  }
  return body;
};
registerPreview('quotas', quotaPreview);
registerPreview('codexbar', quotaPreview);
registerPreview('codex-quota', quotaPreview);
registerPreview('claude-quota', quotaPreview);

registerPreview('quotaring', (w, c) => {
  const d = feedData(c);
  if (!d) return msg(c,t(statusKey(c.feed(c.feedIds[0])?.error || 'waiting')));
  const p = (d.providers || []).find((x) => x.id === (w.options.provider || 'claude'));
  const l = p && (p.limits || [])[Number(w.options.limit || 0)];
  if (!l) return msg(c, t(statusKey(p?.error || '')), 'pv-sub bad');
  const r = 40, circ = 2 * Math.PI * r, dash = (Math.min(100, l.percent) / 100) * circ, e = elapsed(l);
  const tick = e == null ? '' : `<line x1="50" y1="${50 - r - 6}" x2="50" y2="${50 - r + 6}" stroke="var(--pv-fg)" stroke-width="2" transform="rotate(${e * 360} 50 50)"/>`;
  return `<svg viewBox="0 0 100 100" style="flex:1;min-height:0"><circle cx="50" cy="50" r="${r}" class="pv-track"/>
    <circle cx="50" cy="50" r="${r}" fill="none" stroke="${sevColor(l.severity)}" stroke-width="9" stroke-linecap="round" stroke-dasharray="${dash} ${circ}" transform="rotate(-90 50 50)"/>${tick}
    <text x="50" y="56" class="pv-gtext">${Math.round(l.percent)}%</text></svg>
    <div class="pv-sub" style="text-align:center">${esc(p.name)} · ${esc(limitLabel(l))}</div>`;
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
