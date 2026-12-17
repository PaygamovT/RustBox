// Previews of the "computer-apps" group: dictate, discord (+ bar, chat, pings), games, obs, onair, rules,
// steam (+ activity, library). Feeds: see crates/agent/src/providers/computer_apps.rs.
import { registerPreview } from '/editor/render.js';

const feedOf = (c, prefix) => {
  const id = c.feedIds.find((i) => i === prefix || i.startsWith(prefix + ':'));
  const f = id ? c.feed(id) : null;
  return f && f.ok ? f.data : null;
};
const feedError = (c) => {
  for (const id of c.feedIds) { const f = c.feed(id); if (f && !f.ok) return f.error || 'error'; }
  return null;
};
const note = (c, t, bad) => `<div class="pv-center pv-sub${bad ? ' bad' : ''}">${c.esc(t)}</div>`;
const row = (c, left, right, extra = '') => `<div style="display:flex;justify-content:space-between;gap:8px;font-size:min(12cqh,5cqw);${extra}">
  <span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${c.esc(left)}</span><span style="opacity:.65;white-space:nowrap">${c.esc(right || '')}</span></div>`;
const btn = (c, label, on) => `<span style="flex:1;text-align:center;padding:4px 6px;border-radius:8px;font-weight:700;background:${on ? 'var(--pv-accent)' : 'rgba(127,127,127,.25)'};color:${on ? '#fff' : 'inherit'}">${c.esc(label)}</span>`;
const hms = (ms) => { const s = Math.floor((ms || 0) / 1000); const h = Math.floor(s / 3600); const p = (n) => String(n).padStart(2, '0'); return h ? `${h}:${p(Math.floor(s / 60) % 60)}:${p(s % 60)}` : `${p(Math.floor(s / 60))}:${p(s % 60)}`; };

const discordMsg = (d) => ({
  no_credentials: `Discord is not set up. ${d.error || ''}`,
  no_app: 'Discord is not running on the PC',
  needs_approval: 'Approve the connection in the Discord app on the PC',
  declined: 'The connection was declined in Discord',
  error: `Discord: ${d.error || ''}`,
}[d.state] || (d.state === 'ok' ? null : 'Connecting to Discord...'));

const discord = (c) => feedOf(c, 'discord');

registerPreview('discord', (w, c) => {
  const d = discord(c);
  if (!d) return note(c, feedError(c) || 'waiting for Discord...', !!feedError(c));
  const m = discordMsg(d);
  if (m) return note(c, m);
  const ch = d.channel;
  const users = ch ? ch.users.map((u) => row(c, u.name, u.deaf ? 'deaf' : u.muted ? 'muted' : '')).join('') : '';
  const voice = w.options.channels !== false ? (d.guilds || []).flatMap((g) => g.channels.map((x) => row(c, `\u{1F50A} ${x.name}`, g.name))).slice(0, 5).join('') : '';
  const notes = w.options.notifications !== false ? (d.notifications || []).slice(0, 3).map((n) => row(c, `${n.title || n.author}: ${n.body}`, '')).join('') : '';
  return `<div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:3px;overflow:hidden">
    <b>${ch ? c.esc(ch.name) : '<span style="opacity:.6">Not in a voice channel</span>'}</b>${users}
    ${ch ? `<div style="display:flex;gap:4px">${btn(c, 'Mute', d.muted)}${btn(c, 'Deafen', d.deafened)}${btn(c, 'Leave', false)}</div>` : ''}${voice}${notes}</div>`;
});

registerPreview('discord-bar', (w, c) => {
  const d = discord(c);
  if (!d || d.state !== 'ok') return note(c, d ? discordMsg(d) : (feedError(c) || 'waiting for Discord...'));
  if (!d.channel) return w.options.autoHide === false ? note(c, 'Not in a voice channel') : '';
  const bg = w.options.backgroundMode === 'custom' ? w.options.backgroundColor : w.options.backgroundMode === 'theme' ? 'transparent' : '#5865f2';
  return `<div style="flex:1;display:flex;align-items:center;gap:8px;background:${bg};border-radius:8px;padding:2px 8px;color:#fff;min-width:0">
    <b style="flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${c.esc(d.channel.name)} (${d.channel.users.length})</b>${btn(c, 'Mute', d.muted)}${btn(c, 'Deafen', d.deafened)}${w.options.callButtons ? '' : btn(c, 'Leave', false)}</div>`;
});

registerPreview('discord-chat', (w, c) => {
  const d = discord(c);
  if (!d || d.state !== 'ok') return note(c, d ? discordMsg(d) : (feedError(c) || 'waiting for Discord...'));
  const n = d.notifications || [];
  if (!n.length) return note(c, 'No recent messages');
  return `<div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:4px;overflow:hidden">${n.slice(0, 6).map((x) => `<div style="background:rgba(127,127,127,.2);border-radius:8px;padding:3px 8px"><b>${c.esc(x.title || x.author)}</b><div class="pv-sub">${c.esc(x.body)}</div></div>`).join('')}</div>`;
});

registerPreview('discord-pings', (w, c) => {
  const d = discord(c);
  const n = d && d.state === 'ok' ? d.notifications || [] : [];
  if (!n.length) return w.options.autoHide ? '' : note(c, d ? (discordMsg(d) || 'No pings') : 'waiting for Discord...');
  const x = n[0];
  return `<div style="flex:1;display:flex;align-items:center;gap:8px;min-width:0"><b style="flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${c.esc(x.title || x.author)}${w.options.text ? ': ' + c.esc(x.body) : ' pinged you'}</b>${btn(c, 'Next')}${btn(c, 'Clear')}</div>`;
});

registerPreview('obs', (w, c) => {
  const d = feedOf(c, 'obs');
  if (!d) return note(c, feedError(c) || 'waiting for OBS...', !!feedError(c));
  if (!d.connected) return note(c, d.error || 'OBS is not connected');
  const chip = (l, on, ms) => `<span style="flex:1;padding:4px 8px;border-radius:8px;background:${on ? '#ef4444' : 'rgba(127,127,127,.25)'};color:${on ? '#fff' : 'inherit'};font-weight:700;display:flex;justify-content:space-between"><span>${l}</span><span>${on ? hms(ms) : 'off'}</span></span>`;
  const scenes = w.options.scenes !== false ? (d.scenes || []).slice(0, 6).map((s) => btn(c, s, s === d.scene)).join('') : '';
  return `<div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:5px">
    <div style="display:flex;gap:6px">${chip('LIVE', d.streaming, d.stream_ms)}${chip('REC', d.recording, d.record_ms)}</div>
    <div class="pv-sub">Scene: ${c.esc(d.scene || '')}</div>
    ${w.options.control !== false ? `<div style="display:flex;gap:4px">${btn(c, 'Record', d.recording)}${btn(c, 'Pause', d.paused)}${btn(c, 'Stream', d.streaming)}${d.mic ? btn(c, d.mic.muted ? 'Muted' : 'Mic', d.mic.muted) : ''}</div>` : ''}
    <div style="display:flex;gap:4px;flex-wrap:wrap">${scenes}</div></div>`;
});

registerPreview('onair', (w, c) => {
  const od = feedOf(c, 'onair');
  const src = w.options.source || 'both';
  const on = (k) => !!(od && od[k] && od[k].active);
  const obs = (() => { const o = feedOf(c, 'obs'); return !!(o && (o.recording || o.streaming)); })();
  const push = (() => { const p = feedOf(c, 'push'); return !!(p && p.on); })();
  const lit = { mic: on('mic'), camera: on('camera'), obs, push }[src] ?? (on('mic') || on('camera') || obs || push);
  return `<div style="flex:1;display:flex;align-items:center;justify-content:center;border-radius:10px;font-weight:800;font-size:min(34cqh,16cqw);background:${lit ? '#ef4444' : 'rgba(127,127,127,.25)'};color:${lit ? '#fff' : 'inherit'};${lit ? '' : 'opacity:.7'}">${c.esc(w.options.text || 'ON AIR')}</div>`;
});

registerPreview('rules', (w, c) => {
  const d = feedOf(c, 'rules');
  if (!d) return note(c, feedError(c) || 'waiting for the agent...');
  const rows = (d.rules || []).map((r) => row(c, `${r.error ? '⚠' : r.active ? '●' : '○'} ${r.name}`, r.error || (r.active ? 'active' : ''), r.error ? 'color:#f59e0b' : r.active ? 'color:#34d399' : '')).join('');
  return `<div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:3px;overflow:hidden">
    <div style="display:flex;justify-content:space-between"><b>${c.esc(w.options.title || 'Rules')}</b>${btn(c, d.paused_until ? 'Resume' : 'Pause 1 h', !!d.paused_until)}</div>${rows || '<div class="pv-sub">No rules</div>'}</div>`;
});

registerPreview('games', (w, c) => {
  const d = feedOf(c, 'games');
  if (!d) return note(c, feedError(c) || 'waiting for the agent...');
  if (!d.active) return note(c, 'No game is running (collector writes games-live.json)');
  const pts = (d.hist || []).map((v, i, a) => `${(i / Math.max(1, a.length - 1)) * 100},${100 - Math.min(100, (v / (Math.max(...a, 30) * 1.1)) * 100)}`).join(' ');
  return `<div style="flex:1;min-width:0;display:flex;flex-direction:column"><b>${c.esc(d.game)}</b>
    <div class="pv-big">${Math.round(d.fps || 0)}<span class="pv-unit">FPS</span></div>
    <div class="pv-sub">${d.frame_ms ?? '-'} ms &middot; 1% ${d.low1 ?? '-'} &middot; 0.1% ${d.low01 ?? '-'}</div>
    ${w.options.chart !== false && pts ? `<svg viewBox="0 0 100 100" preserveAspectRatio="none" style="flex:1;min-height:0"><polyline points="${pts}" fill="none" stroke="var(--pv-accent)" stroke-width="2" vector-effect="non-scaling-stroke"/></svg>` : ''}</div>`;
});

const ago = (s) => (s < 60 ? `${s} s ago` : s < 3600 ? `${Math.floor(s / 60)} min ago` : s < 86400 ? `${Math.floor(s / 3600)} h ago` : `${Math.floor(s / 86400)} d ago`);

registerPreview('steam', (w, c) => {
  const d = feedOf(c, 'steam');
  if (!d) return note(c, w.options.steam_id ? (feedError(c) || 'waiting for Steam...') : 'Enter your Steam id in the widget settings', !!feedError(c));
  const now = Date.now() / 1000;
  const fr = (d.friends || []).filter((f) => w.options.offline || f.status !== 'offline').slice(0, 8);
  if (!fr.length) return note(c, 'No friends online');
  return `<div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:3px;overflow:hidden">${fr.map((f) => row(c, `${f.status === 'playing' ? '●' : f.status === 'offline' ? '○' : '●'} ${f.name}`, f.game ? `Playing ${f.game}` : f.status === 'offline' && f.last_logoff ? ago(Math.max(0, Math.floor(now - f.last_logoff))) : f.status, f.game ? 'color:#34d399' : '')).join('')}</div>`;
});

registerPreview('steam-activity', (w, c) => {
  const d = feedOf(c, 'steam-activity');
  if (!d) return note(c, w.options.steam_id ? (feedError(c) || 'waiting for Steam...') : 'Enter your Steam id in the widget settings', !!feedError(c));
  if (!(d.events || []).length) return note(c, 'Nothing yet');
  return `<div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:3px;overflow:hidden">${d.events.slice(0, 8).map((e) => row(c, e.text, ago(Math.max(0, Math.floor((Date.now() - e.t) / 1000))))).join('')}</div>`;
});

registerPreview('steam-library', (w, c) => {
  const d = feedOf(c, 'steam-library');
  if (!d) return note(c, feedError(c) || 'reading the library...');
  if (d.supported === false) return note(c, 'Steam is not installed on this PC');
  const favs = (Array.isArray(w.options.favorites) ? w.options.favorites : []).map((f) => String(f).trim().toLowerCase()).filter(Boolean);
  const isFav = (g) => favs.indexOf(g.name.toLowerCase()) >= 0 ? favs.indexOf(g.name.toLowerCase()) : favs.indexOf(String(g.appid));
  const fav = d.games.filter((g) => isFav(g) >= 0).sort((a, b) => isFav(a) - isFav(b));
  const rest = w.options.onlyFavorites ? [] : d.games.filter((g) => isFav(g) < 0);
  const list = [...fav, ...rest].slice(0, Math.max(1, Math.min(60, w.options.limit || 8)));
  if (!list.length) return note(c, 'No games found');
  return `<div style="flex:1;min-width:0;display:grid;grid-template-columns:repeat(auto-fill,minmax(110px,1fr));gap:5px;align-content:start;overflow:hidden">${list.map((g) => `<div style="background:rgba(127,127,127,.22);border-radius:8px;padding:6px 8px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-weight:600">${c.esc(g.name)}</div>`).join('')}</div>`;
});

registerPreview('dictate', (w, c) => `<div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:5px">
  <div style="flex:1;background:rgba(127,127,127,.2);border-radius:10px;padding:8px;opacity:.7">Tap to write</div>
  <div style="display:flex;gap:4px">${btn(c, w.options.control ? 'Type on PC' : 'Typing is off', !!w.options.control)}${btn(c, 'Clear')}</div>
  ${w.options.keys ? `<div style="display:flex;gap:2px">${['Enter', 'Bksp', 'Esc', 'Tab', '<', '^', 'v', '>'].map((k) => btn(c, k)).join('')}</div>` : ''}</div>`);
