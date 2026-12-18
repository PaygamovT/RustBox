// Previews of the "deck-streaming" group (Control Deck): obs-* widgets, meeting-controls, meeting-profile,
// focus-profile, meeting-status, meeting-timer, discord-controls, presentation.
// Feeds: see crates/agent/src/providers/deck_streaming.rs.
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
const title = (w, c) => (w.options.title ? `<b style="font-size:min(11cqh,5cqw)">${c.esc(w.options.title)}</b>` : '');
const wrap = (w, c, inner) => `<div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:4px;overflow:hidden">${title(w, c)}${inner}</div>`;
const btn = (c, label, on, off) => `<span style="flex:1;min-width:0;text-align:center;padding:5px 6px;border-radius:8px;font-weight:700;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;background:${on ? 'var(--pv-accent)' : 'rgba(127,127,127,.25)'};color:${on ? '#fff' : 'inherit'};opacity:${off ? .45 : 1}">${c.esc(label)}</span>`;
const grid = (items) => `<div style="display:flex;flex-wrap:wrap;gap:4px">${items.map((x) => `<div style="flex:1 1 30%;display:flex">${x}</div>`).join('')}</div>`;
const hms = (ms) => { const s = Math.floor((ms || 0) / 1000); const p = (n) => String(n).padStart(2, '0'); return s >= 3600 ? `${Math.floor(s / 3600)}:${p(Math.floor(s / 60) % 60)}:${p(s % 60)}` : `${p(Math.floor(s / 60))}:${p(s % 60)}`; };
const noControl = (w) => (w.options.control ? '' : '<div class="pv-sub" style="font-size:min(9cqh,4cqw)">control is off in the settings</div>');

// An OBS widget: waits, shows the connection error, else calls fn(data).
function obsPreview(type, fn) {
  registerPreview(type, (w, c) => {
    const d = feedOf(c, 'obsdeck');
    if (!d) return note(c, feedError(c) || 'waiting for OBS...', !!feedError(c));
    if (d.connected !== true) return note(c, d.error || 'OBS is not connected');
    return wrap(w, c, fn(w, c, d) + noControl(w));
  });
}

obsPreview('obs-scenes', (w, c, d) => grid((d.scenes || []).map((s) => btn(c, s, s === d.scene))));
obsPreview('obs-sources', (w, c, d) => (d.sources || []).length
  ? grid(d.sources.map((s) => btn(c, `${s.enabled ? '\u25CF' : '\u25CB'} ${s.name}`, s.enabled)))
  : note(c, 'No sources in the current scene'));
obsPreview('obs-mixer', (w, c, d) => {
  const vertical = w.options.layout === 'vertical';
  const rows = (d.inputs || []).map((i) => {
    const pos = i.db == null ? 0 : Math.max(0, Math.min(1, (i.db + 60) / 60)) * 100;
    const bar = `<div style="${vertical ? 'width:10px;height:100%;' : 'flex:1;height:10px;'}background:rgba(127,127,127,.3);border-radius:5px;position:relative;overflow:hidden"><div style="position:absolute;${vertical ? `bottom:0;left:0;right:0;height:${pos}%` : `left:0;top:0;bottom:0;width:${pos}%`};background:${i.muted ? '#888' : 'var(--pv-accent)'}"></div></div>`;
    return vertical
      ? `<div style="flex:1;display:flex;flex-direction:column;align-items:center;gap:3px;min-width:0"><span style="font-size:min(8cqh,4cqw);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;max-width:100%">${c.esc(i.name)}</span>${bar}${btn(c, i.muted ? 'Muted' : 'Mute', i.muted)}</div>`
      : `<div style="display:flex;align-items:center;gap:6px"><span style="width:30%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${c.esc(i.name)}</span>${bar}<span style="width:25%;display:flex">${btn(c, i.muted ? 'Muted' : 'Mute', i.muted)}</span></div>`;
  });
  if (!rows.length) return note(c, 'No OBS inputs found');
  return vertical ? `<div style="flex:1;display:flex;gap:6px;min-height:0">${rows.join('')}</div>` : rows.join('');
});
obsPreview('obs-recording', (w, c, d) => `<div style="display:flex;gap:4px">${[['REC', d.recording, d.record_ms, d.paused ? '#e8a838' : '#e24a4a'], ['LIVE', d.streaming, d.stream_ms, '#e24a4a']]
  .map(([l, on, ms, col]) => `<span style="flex:1;border-radius:8px;padding:5px 8px;font-weight:700;background:${on ? col : 'rgba(127,127,127,.25)'};color:${on ? '#fff' : 'inherit'}">${l} ${on ? hms(ms) : 'off'}</span>`).join('')}</div>
  <div style="display:flex;gap:4px">${btn(c, d.recording ? 'Stop rec' : 'Record', d.recording)}${btn(c, d.paused ? 'Resume' : 'Pause', d.paused, !d.recording)}${btn(c, d.streaming ? 'Stop live' : 'Go live', d.streaming)}</div>`);
obsPreview('obs-replay', (w, c, d) => d.available
  ? `<div class="pv-sub">${d.active ? 'Replay buffer running' : 'Replay buffer stopped'}</div><div style="display:flex;gap:4px">${btn(c, d.active ? 'Stop' : 'Start', d.active)}${btn(c, 'Save replay', false, !d.active)}</div>`
  : note(c, 'The replay buffer is not enabled in OBS'));
obsPreview('obs-transition', (w, c, d) => `${grid((d.transitions || []).map((t) => btn(c, t, t === d.transition)))}
  <div style="display:flex;gap:4px;align-items:center">${btn(c, '-')}<b style="flex:2;text-align:center">${d.duration == null || d.fixed ? 'no duration' : d.duration + ' ms'}</b>${btn(c, '+')}</div>`);
obsPreview('obs-camera', (w, c, d) => d.available
  ? `<div style="display:flex">${btn(c, d.active ? 'Stop virtual camera' : 'Start virtual camera', d.active)}</div>`
  : note(c, 'The virtual camera is not available in this OBS'));

const slots = (w) => {
  const app = w.options.app || 'zoom';
  const all = [['mic', 'Mic'], ['camera', 'Camera'], ['share', 'Share'], ['hand', 'Hand'], ['leave', 'Leave']];
  if (app === 'custom') return all.filter(([s]) => (w.options[`${s}_keys`] || '').trim());
  if (app === 'meet') return all.filter(([s]) => ['mic', 'camera', 'hand'].includes(s));
  return all;
};
registerPreview('meeting-controls', (w, c) => {
  const od = feedOf(c, 'onair');
  const use = (k) => od && od[k] && od[k].active;
  const list = slots(w);
  if (!list.length) return note(c, 'Enter the shortcuts in the widget settings');
  return wrap(w, c, grid(list.map(([s, l]) => btn(c, (s === 'mic' && use('mic')) || (s === 'camera' && use('camera')) ? `${l} \u00B7 live` : l, (s === 'mic' && use('mic')) || (s === 'camera' && use('camera'))))) + noControl(w));
});
const names = (text) => { const out = []; for (const l of (text || '').split('\n').map((x) => x.trim())) { if (!l || l.startsWith('#') || !l.includes(':')) continue; const n = l.split(':')[0].trim(); if (n && !out.includes(n)) out.push(n); } return out; };
for (const t of ['meeting-profile', 'focus-profile']) {
  registerPreview(t, (w, c) => {
    const n = names(w.options.profiles);
    return n.length ? wrap(w, c, grid(n.map((x) => btn(c, x, false))) + noControl(w)) : note(c, 'Write your routines in the widget settings (Name: step; step)');
  });
}
registerPreview('meeting-status', (w, c) => {
  const od = feedOf(c, 'onair'), ob = feedOf(c, 'obs');
  const dev = (k) => !od ? [false, '...'] : !od[k].supported ? [false, 'n/a'] : od[k].active ? [true, (od[k].apps || []).join(', ') || 'in use'] : [false, 'off'];
  const rec = ob && ob.connected ? (ob.recording ? [true, ob.paused ? 'paused' : 'recording', 'REC'] : ob.streaming ? [true, 'streaming', 'LIVE'] : [false, 'idle', 'REC']) : [false, 'OBS off', 'REC'];
  const tile = (l, [on, sub]) => `<div style="flex:1;border-radius:10px;padding:6px;text-align:center;background:${on ? '#e24a4a' : 'rgba(127,127,127,.25)'};color:${on ? '#fff' : 'inherit'}"><b>${l}</b><div style="font-size:min(9cqh,4cqw)">${c.esc(sub)}</div></div>`;
  return wrap(w, c, `<div style="flex:1;display:flex;gap:4px">${tile('MIC', dev('mic'))}${tile('CAM', dev('camera'))}${tile(rec[2], rec)}</div>`);
});
registerPreview('meeting-timer', (w, c) => {
  const d = feedOf(c, 'meetingtimer');
  if (!d) return note(c, feedError(c) || 'waiting for the PC...', !!feedError(c));
  const limit = (Number(w.options.minutes) || 30) * 60000;
  const over = d.elapsed_ms >= limit;
  return wrap(w, c, `<div class="pv-center"><div class="pv-big" style="${over ? 'color:#e24a4a' : ''}">${hms(d.elapsed_ms)}</div><div class="pv-sub">${over ? 'overtime +' + hms(d.elapsed_ms - limit) : d.running ? 'of ' + (Number(w.options.minutes) || 30) + ' min' : 'paused'}</div></div>
    <div style="display:flex;gap:4px">${btn(c, d.running ? 'Pause' : 'Start', d.running)}${btn(c, 'Reset', false, !d.elapsed_ms)}</div>`);
});
registerPreview('discord-controls', (w, c) => {
  const d = feedOf(c, 'discord');
  if (!d) return note(c, feedError(c) || 'waiting for Discord...', !!feedError(c));
  if (d.state !== 'ok') return note(c, ({ no_credentials: 'Discord is not set up', no_app: 'Discord is not running on the PC', needs_approval: 'Approve the connection in Discord', declined: 'The connection was declined in Discord' })[d.state] || (d.state === 'error' ? `Discord: ${d.error || ''}` : 'Connecting to Discord...'));
  return wrap(w, c, `<div style="text-align:center;font-weight:700">${d.channel ? c.esc(d.channel.name) : '<span style="opacity:.6">Not in a voice channel</span>'}</div>
    <div style="display:flex;gap:4px">${btn(c, 'Mute', d.muted)}${btn(c, 'Deafen', d.deafened)}${btn(c, 'Leave', false, !d.channel)}</div>${noControl(w)}`);
});
registerPreview('presentation', (w, c) => wrap(w, c, `<div style="flex:1;display:flex;gap:4px;font-size:min(14cqh,6cqw)">${btn(c, '\u25C0 Prev')}${btn(c, 'Next \u25B6')}</div>
  <div style="display:flex;gap:4px">${btn(c, 'Start')}${btn(c, 'Blank')}${btn(c, 'End')}</div>${noControl(w)}`));
