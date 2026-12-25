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
const local = (ms) => {
  const time = span(ms).replace(/ 0[hm]$/, '');
  return currentLang() === 'ru' ? time.replace('h', ' ч').replace('m', ' мин').replace('d', ' д') : time;
};
const until = (l) => (l?.resets_at > Date.now() ? (l.about ? '~' : '') + local(l.resets_at - Date.now()) : '');
const reset = (l) => (until(l) ? esc(t('p.quota.reset', { time: until(l) })) : '');

// The same look as the phone panel (crates/phone/src/widgets/ai_code/card.rs).
const BRANDS = { claude: ['#d95f3b', '#ffb88f', '#e07450'], codex: ['#4d6bff', '#5ce6ff', '#4582ff'] };
const brandOf = (id) => BRANDS[id] ?? ['var(--pv-accent)', 'var(--pv-accent)', 'var(--pv-accent)'];
const toneOf = (id, sev) => ({ critical: ['#ff3d55', '#ff8a80'], warning: ['#ff9a1f', '#ffd75e'] })[sev] ?? brandOf(id);
const polar = (r, deg) => { const a = (deg * Math.PI) / 180; return `${(110 + r * Math.cos(a)).toFixed(2)} ${(98 + r * Math.sin(a)).toFixed(2)}`; };

function brandMark(id, x, y, size) {
  if (id !== 'claude') {
    const k = size / 24;
    return `<g transform="translate(${x - size / 2} ${y - size / 2}) scale(${k})" fill="none" stroke="var(--to)" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M7 9l3 3-3 3M12.5 15.5h4"/></g>`;
  }
  return `<g stroke="var(--mid)" stroke-width="${size * 0.105}" stroke-linecap="round">${Array.from({ length: 11 }, (_, i) => {
    const a = (i / 11) * 2 * Math.PI - 1.45, len = size * [0.5, 0.43, 0.47][i % 3];
    return `<path d="M${x} ${y}L${(x + Math.cos(a) * len).toFixed(2)} ${(y + Math.sin(a) * len).toFixed(2)}"/>`;
  }).join('')}</g>`;
}

// One circle: 5 hours above (40 % of it), the week below (60 %); both empty from the right.
function gauge(id, pair, withNumbers) {
  const half = (l, upper) => {
    const r = 93.7, gap = 4.8, dir = upper ? 1 : -1, sweep = (upper ? 144 : 216) - 2 * gap;
    const at = (f) => 198 + dir * (gap + sweep * f);
    const arc = (f) => `M${polar(r, at(0))}A${r} ${r} 0 ${sweep * f > 180 ? 1 : 0} ${upper ? 1 : 0} ${polar(r, at(f))}`;
    const [from, to] = toneOf(id, l?.severity), key = `q${id}${upper ? 'u' : 'd'}${l?.severity ?? ''}`;
    const left = remaining(l), f = left === null ? 0 : left / 100, time = l ? elapsed(l) : null;
    let ring;
    if (id === 'claude') {
      const n = upper ? 25 : 37;
      ring = Array.from({ length: n }, (_, i) => {
        const g = i / (n - 1), lit = f * n > i;
        return `<path d="M${polar(r - 7.5, at(g))}L${polar(r + 7.5, at(g))}" stroke="${lit ? `color-mix(in srgb,${to} ${Math.round(g * 100)}%,${from})` : 'currentColor'}" ${lit ? '' : 'opacity=".16"'}/>`;
      }).join('');
      ring = `<g stroke-width="3.4" stroke-linecap="round">${ring}</g>`;
    } else {
      ring = `<linearGradient id="${key}" gradientUnits="userSpaceOnUse" x1="${110 - r}" x2="${110 + r}" y1="0" y2="0"><stop stop-color="${from}"/><stop offset="1" stop-color="${to}"/></linearGradient>
        <g fill="none" stroke-width="12.5" stroke-linecap="round"><path d="${arc(1)}" stroke="currentColor" opacity=".13"/>
        ${f > 0 ? `<path class="quota-lit" d="${arc(f)}" stroke="url(#${key})"/><circle cx="${polar(r, at(f)).split(' ')[0]}" cy="${polar(r, at(f)).split(' ')[1]}" r="2.5" fill="#fff" stroke="none"/>` : ''}</g>`;
    }
    const mark = time == null ? '' : (([x, y]) => `<circle cx="${x}" cy="${y}" r="2.2" fill="currentColor" opacity=".7"/>`)(polar(id === 'claude' ? r + 13 : r, at(1 - time)).split(' '));
    const y = 98 + (upper ? -23.5 : 21.5), ly = 98 + (upper ? -54.5 : 52.5);
    const low = ['critical', 'warning'].includes(l?.severity) ? sevColor(l.severity) : 'currentColor';
    return ring + mark + (withNumbers ? `<text x="110" y="${y}" font-size="35" font-weight="700" fill="${low}">${left ?? '—'}${left === null ? '' : '<tspan font-size="18" opacity=".62">%</tspan>'}</text>
      <text class="quota-window-label" x="110" y="${ly}" font-size="13" font-weight="600" opacity=".65">${esc(t(upper ? 'p.quota.hours' : 'p.quota.week'))}</text>` : '');
  };
  return `<svg class="quota-arcs" viewBox="0 ${id === 'claude' ? -10 : -3} 220 ${id === 'claude' ? 216 : 202}" text-anchor="middle" dominant-baseline="central" fill="currentColor">
    ${half(pair[0], true)}${half(pair[1], false)}${withNumbers ? '' : brandMark(id, 110, 98, 60)}</svg>`;
}
function originalRings(limits, showReset) {
  return `<div class="quota-original-rings">${limits.map(l => {
    const used = Math.max(0, Math.min(100, Number(l.percent) || 0));
    const elapsedTime = elapsed(l);
    const tint = ['critical', 'warning'].includes(l.severity) ? sevColor(l.severity) : 'var(--mid)';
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
  const [from, to, glow] = brandOf(c.id), pair = planned.some(Boolean) ? planned : null;
  const style = `--from:${from};--to:${to};--glow:${glow};--mid:color-mix(in srgb,${from} 45%,${to})`;
  const mark = (size) => `<svg class="quota-mark" viewBox="0 0 24 24">${brandMark(c.id, 12, 12, size)}</svg>`;
  if (!limits.length) {
    return `<section class="quota" style="${style}"><div class="quota-empty">${mark(22)}<b>${esc(c.name)}</b><span>${esc(t(statusKey(c.error)))}</span></div></section>`;
  }
  const old = c.error ? (c.updated_at ? t('p.quota.updated', { time: local(Date.now() - c.updated_at) }) : t('p.quota.stale')) : '';
  const names = [t('p.quota.hours'), t('p.quota.week')];
  if (compact && pair && !rings) {
    return `<section class="quota small" style="${style}">${gauge(c.id, pair, false)}<div class="quota-side"><b title="${esc(old)}">${esc(c.name)}${old ? ' <i></i>' : ''}</b>
      ${pair.map((l, i) => `<div><strong>${remaining(l) ?? '—'}<small>%</small></strong><span>${esc(names[i])}</span></div>`).join('')}</div></section>`;
  }
  const others = limits.filter((l) => !planned.includes(l)).filter(() => !pair || showExtra);
  const rows = rings ? '' : others.map((l) => {
    const left = remaining(l), tick = elapsed(l);
    return pair ? `<small>${esc(limitLabel(l))} · ${left}%</small>` : `<div>${esc(limitLabel(l))} · ${left}%${bar(left, l.severity, tick == null ? null : 1 - tick)}${showReset ? `<small>${reset(l) || esc(l.desc || '')}</small>` : ''}</div>`;
  }).join('');
  const details = [session?.folder, session?.model].filter(Boolean);
  if (session?.context_window > 0 && Number.isFinite(session.context_used)) details.push(t('p.quota.context', { n: Math.min(100, Math.round((session.context_used / session.context_window) * 100)) }));
  const shown = showExtra ? limits : planned.every(Boolean) ? planned : limits.slice(0, 2);
  return `<section class="quota" style="${style}">
    <div class="quota-head">${mark(24)}<b>${esc(c.name)}</b>${c.plan ? `<em>${esc(c.plan)}</em>` : ''}<small>${esc(t(rings ? 'p.quota.used' : 'p.quota.left').toLowerCase())}</small></div>
    ${rings ? originalRings(shown, showReset) : pair ? gauge(c.id, pair, true) : ''}
    ${pair && !rings && showReset ? `<div class="quota-resets">${pair.map((l, i) => `<div><small>${esc(names[i])}</small><b>↻ ${esc(until(l) || '—')}</b></div>`).join('')}</div>` : ''}
    <div class="quota-extra">${rows}</div>
    ${old ? `<small class="quota-note" style="color:${WARN}">${esc(old)}</small>` : ''}
    ${session && details.length ? `<small class="quota-note">${esc(details.join(' · '))}</small>` : ''}
    ${c.extra && showExtra ? `<small class="quota-note">${esc(c.extra)}</small>` : ''}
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
