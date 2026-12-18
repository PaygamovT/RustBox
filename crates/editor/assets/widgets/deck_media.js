// Previews of the Control Deck media widgets: media-sources, media-remote, media-seek, media-modes,
// media-sleep, media-favorites, media-queue, spotify-library, playlists, plex-queue, plex-playlists,
// phone-queue, soundboard, radio. Live feed data when the agent has it, a sample otherwise.
import { registerPreview } from '/editor/render.js';

const msg = (text, bad) => `<div class="pv-center pv-sub${bad ? ' bad' : ''}">${text}</div>`;
const BAD = '#ef4444', GOOD = '#22c55e';
const wrap = (inner) => `<div style="flex:1;min-width:0;display:flex;flex-direction:column;overflow:hidden;font-size:min(9cqh,5cqw);gap:.35em">${inner}</div>`;
const head = (w, ctx, label, note) => `<div class="pv-label" style="display:flex;justify-content:space-between"><span>${ctx.esc((w.options.title || '').trim() || label)}</span><span>${ctx.esc(note || '')}</span></div>`;
const btn = (text, on, off) => `<div style="flex:1;text-align:center;padding:.55em .3em;border-radius:8px;font-weight:700;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;${off ? 'opacity:.35;' : ''}background:${on ? 'var(--pv-accent)' : 'color-mix(in srgb,var(--pv-fg) 14%,transparent)'};color:${on ? '#fff' : 'inherit'}">${text}</div>`;
const row = (left, right, sub, on) => `<div style="padding:.35em .5em;border-radius:7px;background:${on ? 'color-mix(in srgb,var(--pv-accent) 22%,transparent)' : 'color-mix(in srgb,var(--pv-fg) 10%,transparent)'}">
  <div style="display:flex;justify-content:space-between;gap:.6em"><b style="white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${left}</b><span style="opacity:.65">${right ?? ''}</span></div>
  ${sub ? `<div class="pv-sub" style="font-size:.85em;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${sub}</div>` : ''}</div>`;
const ms = (v) => { const s = Math.max(0, Math.floor((v || 0) / 1000)); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`; };
const bar = (f) => `<div class="pv-bar" style="height:.6em"><i style="width:${Math.round(Math.max(0, Math.min(1, f)) * 100)}%"></i></div>`;

/** Data of the feed whose id starts with `prefix`; `sample` when the agent has not sent any yet. */
function data(ctx, prefix, sample) {
  const id = ctx.feedIds.find((i) => i.startsWith(prefix));
  const f = id && ctx.feed(id);
  if (f && f.ok) return f.data.supported === false ? { html: msg('Needs Windows on the PC') } : { d: f.data };
  if (f && !f.ok) return { html: msg(ctx.esc(f.error || 'Error'), true) };
  return { d: sample, sample: true };
}

const SESSIONS = { selected: 'Spotify.exe', sessions: [
  { id: 'Spotify.exe', app: 'Spotify', title: 'Night Drive', artist: 'Kavinsky', status: 'playing', pos_ms: 83000, dur_ms: 226000, can_prev: true, can_next: true, can_toggle: true, can_seek: true, can_shuffle: true, can_repeat: true, shuffle: true, repeat: 'list' },
  { id: 'chrome.exe', app: 'Chrome', title: 'Lo-fi stream', artist: '', status: 'paused', can_toggle: true },
] };

function pick(d, pinned) {
  const l = d.sessions || [];
  const same = (s, n) => n && (String(s.id).toLowerCase() === n.toLowerCase() || String(s.app).toLowerCase() === n.toLowerCase());
  if (pinned && pinned.trim()) return l.find((s) => same(s, pinned.trim()));
  return l.find((s) => same(s, d.selected)) || l.find((s) => s.current) || l[0];
}

function player(w, ctx, body, label) {
  const { d, html, sample } = data(ctx, 'dmedia', SESSIONS); if (!d) return html;
  const s = pick(d, w.options.player);
  if (!s) return msg(w.options.player ? `'${ctx.esc(w.options.player)}' is not running` : 'No media player is running');
  return wrap(head(w, ctx, label, sample ? 'sample' : s.app) + body(s, d));
}

registerPreview('media-sources', (w, ctx) => {
  const { d, html, sample } = data(ctx, 'dmedia', SESSIONS); if (!d) return html;
  const rows = d.sessions.map((s) => row(ctx.esc(s.app), s.status === 'playing' ? '▶' : '❚❚', ctx.esc([s.title, s.artist].filter(Boolean).join(' - ')), s.id === d.selected));
  return wrap(head(w, ctx, 'MEDIA SOURCES', sample ? 'sample' : '') + (rows.join('') || msg('No media player is running')));
});

registerPreview('media-remote', (w, ctx) => player(w, ctx, (s, d) => `
  ${w.options.showSources ? `<div style="display:flex;gap:.3em">${d.sessions.map((o) => btn(ctx.esc(o.app), o.id === s.id)).join('')}</div>` : ''}
  <div class="pv-center" style="margin:auto"><div class="pv-sub">${ctx.esc(s.app)}</div><b style="font-size:1.4em">${ctx.esc(s.title || 'Nothing playing')}</b><div class="pv-sub">${ctx.esc(s.artist || '')}</div></div>
  <div style="display:flex;gap:.5em;justify-content:center;font-size:1.6em">${btn('⏮', 0, !s.can_prev)}${btn(s.status === 'playing' ? '❚❚' : '▶', 1, !s.can_toggle)}${btn('⏭', 0, !s.can_next)}</div>`, 'MEDIA REMOTE'));

registerPreview('media-seek', (w, ctx) => player(w, ctx, (s) => `
  <div class="pv-center" style="margin:auto"><b>${ctx.esc(s.title || 'Nothing playing')}</b><div class="pv-sub">${ctx.esc(s.artist || '')}</div></div>
  ${bar((s.pos_ms || 0) / (s.dur_ms || 1))}
  <div style="display:flex;justify-content:space-between"><b>${ms(s.pos_ms)}</b><span style="opacity:.65">${s.dur_ms ? ms(s.dur_ms) : '--:--'}</span></div>
  <div style="display:flex;gap:.3em">${['-30s', '-10s', '+10s', '+30s'].map((t) => btn(t, 0, !s.can_seek)).join('')}</div>`, 'PLAYBACK POSITION'));

registerPreview('media-modes', (w, ctx) => player(w, ctx, (s) => `
  <div style="display:flex;gap:.5em;margin:auto 0">${btn(s.shuffle ? 'Shuffle: on' : 'Shuffle: off', s.shuffle && s.can_shuffle, !s.can_shuffle)}
  ${btn({ list: 'Repeat: all', track: 'Repeat: one' }[s.repeat] || 'Repeat: off', s.repeat && s.repeat !== 'none' && s.can_repeat, !s.can_repeat)}</div>`, 'SHUFFLE AND REPEAT'));

registerPreview('media-sleep', (w, ctx) => {
  const { d: st, html, sample } = data(ctx, 'dmedia-sleep', { active: false }); if (!st) return html;
  const minutes = Number(w.options.minutes) || 30;
  const mid = st.active
    ? `<div class="pv-center"><b style="font-size:2em">${String(Math.floor(st.remaining_s / 60)).padStart(2, '0')}:${String(st.remaining_s % 60).padStart(2, '0')}</b><div class="pv-sub">${st.fading ? 'Fading out...' : 'Pauses ' + ctx.esc(st.player || '')}</div></div>${bar(1 - st.remaining_s / st.total_s)}${btn('Cancel')}`
    : `<div style="display:flex;align-items:center;gap:.5em;margin:auto 0">${btn('-')}<b style="flex:3;text-align:center;font-size:1.8em">${minutes} min</b>${btn('+')}</div><div class="pv-sub" style="text-align:center">Fades the player in the last 30 s, then pauses it</div>${btn('Start', 1)}`;
  return wrap(head(w, ctx, 'SLEEP TIMER', sample ? 'sample' : '') + mid);
});

const NOW = { connected: true, track: { name: 'Night Drive', artist: 'Kavinsky' }, saved: false, is_playing: true, context: '' };
registerPreview('media-favorites', (w, ctx) => {
  const { d, html, sample } = data(ctx, 'spotify-now', NOW); if (!d) return html;
  if (!d.track) return msg('Nothing is playing on Spotify');
  return wrap(head(w, ctx, 'SPOTIFY FAVORITES', sample ? 'sample' : '') + `<div class="pv-center"><b>${ctx.esc(d.track.name)}</b><div class="pv-sub">${ctx.esc(d.track.artist)}</div>
    <div style="font-size:3em;line-height:1.2;color:${d.saved ? GOOD : 'inherit'}">${d.saved ? '♥' : '♡'}</div><div class="pv-sub">${d.saved ? 'In your library (tap to remove)' : 'Tap to save to your library'}</div></div>`);
});

const QUEUE = { connected: true, device: 'PC', is_playing: true, playing: { name: 'Night Drive', artist: 'Kavinsky' }, queue: [
  { name: 'Nightcall', artist: 'Kavinsky', dur_ms: 258000 }, { name: 'A Real Hero', artist: 'College', dur_ms: 270000 }, { name: 'Resonance', artist: 'HOME', dur_ms: 212000 }] };
registerPreview('media-queue', (w, ctx) => {
  const { d, html, sample } = data(ctx, 'spotify-queue', QUEUE); if (!d) return html;
  if (!d.playing) return msg('Nothing is playing on Spotify');
  const cov = (id) => (w.options.covers !== false && d.covers && d.covers[id] ? `<img src="data:image/jpeg;base64,${d.covers[id]}" style="width:2.4em;height:2.4em;border-radius:5px;object-fit:cover">` : '');
  return wrap(head(w, ctx, 'SPOTIFY QUEUE', sample ? 'sample' : d.device || '') + `<div style="display:flex;gap:.5em;align-items:center">${cov(d.playing.id)}<div style="flex:1;min-width:0"><b>${ctx.esc(d.playing.name)}</b><div class="pv-sub">${ctx.esc(d.playing.artist)}</div></div>${w.options.controls !== false ? '<div style="opacity:.8">⏮ ' + (d.is_playing ? '❚❚' : '▶') + ' ⏭</div>' : ''}</div>
    <div class="pv-label">Up next</div>${d.queue.slice(0, 8).map((t) => row(ctx.esc(t.name), ms(t.dur_ms), ctx.esc(t.artist))).join('')}`);
});

const LIB = { connected: true, playlists: [{ id: 'liked', name: 'Liked Songs', total: 312 }, { id: 'a', name: 'Road trip', total: 48 }, { id: 'b', name: 'Focus', total: 120 }], open: null, covers: {} };
registerPreview('spotify-library', (w, ctx) => {
  const { d, html, sample } = data(ctx, 'spotify-lib', LIB); if (!d) return html;
  if (d.open) return wrap(`<div style="color:var(--pv-accent);font-weight:700">‹ ${ctx.esc(d.open.name)}</div>${d.open.tracks.slice(0, 9).map((t) => row(ctx.esc(t.name), ms(t.dur_ms), ctx.esc(t.artist))).join('')}`);
  return wrap(head(w, ctx, 'SPOTIFY LIBRARY', sample ? 'sample' : '') + d.playlists.slice(0, 9).map((p) => row(ctx.esc(p.name), '', `${p.total} tracks`)).join(''));
});

registerPreview('playlists', (w, ctx) => {
  const lines = (w.options.items || []).map((l) => String(l).trim()).filter(Boolean);
  if (!lines.length) return msg('Add playlists in the options (Name|link)');
  const name = (l, i) => { const [n] = l.split('|'); return l.includes('|') && n.trim() ? n.trim() : `Playlist ${i + 1}`; };
  return wrap(head(w, ctx, 'PLAYLISTS', '') + `<div style="display:flex;flex-wrap:wrap;gap:.4em">${lines.map((l, i) => `<div style="flex:1 1 40%">${btn(ctx.esc(name(l, i)))}</div>`).join('')}</div>`);
});

const PLEXQ = { connected: true, player: 'Plexamp', now: { title: 'Night Drive', artist: 'Kavinsky', album: 'OutRun', dur_ms: 226000, pos_ms: 80000 }, queue: [
  { title: 'Night Drive', artist: 'Kavinsky', dur_ms: 226000, current: true }, { title: 'Nightcall', artist: 'Kavinsky', dur_ms: 258000 }, { title: 'Roadgame', artist: 'Kavinsky', dur_ms: 230000 }] };
registerPreview('plex-queue', (w, ctx) => {
  const { d, html, sample } = data(ctx, 'plex-queue', PLEXQ); if (!d) return html;
  if (!d.player) return msg('No Plex player is playing');
  return wrap(head(w, ctx, 'PLEX QUEUE', sample ? 'sample' : d.player) + `<b>${ctx.esc(d.now.title)}</b><div class="pv-sub">${ctx.esc(d.now.artist)}</div>${bar(d.now.pos_ms / (d.now.dur_ms || 1))}
    ${(d.queue || []).slice(0, 8).map((t) => row(ctx.esc(t.title), ms(t.dur_ms), ctx.esc(t.artist), t.current)).join('') || `<div class="pv-sub">${ctx.esc(d.note || 'The queue is empty')}</div>`}`);
});

const PLEXP = { connected: true, players: ['Plexamp'], playlists: [{ id: '1', title: 'Chill', count: 42, dur_ms: 9000000 }, { id: '2', title: 'Gym', count: 25, dur_ms: 5400000 }] };
registerPreview('plex-playlists', (w, ctx) => {
  const { d, html, sample } = data(ctx, 'plex-playlists', PLEXP); if (!d) return html;
  const ids = (w.options.ids || []).map((s) => String(s).trim().toLowerCase()).filter(Boolean);
  const list = d.playlists.filter((p) => !ids.length || ids.includes(String(p.id)) || ids.includes(p.title.toLowerCase()));
  return wrap(head(w, ctx, 'PLEX PLAYLISTS', sample ? 'sample' : (d.players || [])[0] || '') + (list.map((p) => row(ctx.esc(p.title), `${Math.round(p.dur_ms / 60000)}m`, `${p.count} tracks`)).join('') || msg('No audio playlists')));
});

registerPreview('phone-queue', (w, ctx) => wrap(head(w, ctx, 'PHONE QUEUE', '') + msg('Needs an Android media-session bridge that RustBox does not include yet')));

registerPreview('soundboard', (w, ctx) => {
  const { d, html, sample } = data(ctx, 'soundboard', { sounds: [{ name: 'Airhorn', file: 'a' }, { name: 'Applause', file: 'b' }, { name: 'Drumroll', file: 'c' }, { name: 'Sad trombone', file: 'd' }], playing: null });
  if (!d) return html;
  if (!(d.sounds || []).length) return msg('No sound files in the folder');
  return wrap(head(w, ctx, 'SOUNDBOARD', sample ? 'sample' : '') + `<div style="display:flex;flex-wrap:wrap;gap:.4em">${d.sounds.map((s) => `<div style="flex:1 1 30%">${btn(ctx.esc(s.name), s.file === d.playing)}</div>`).join('')}</div>${d.error ? `<div class="pv-sub bad">${ctx.esc(d.error)}</div>` : ''}`);
});

registerPreview('radio', (w, ctx) => {
  const { d, html } = data(ctx, 'radio', { playing: null, status: 'stopped' }); if (!d) return html;
  const ids = (w.options.ids || []).map((s) => String(s).trim().toLowerCase()).filter(Boolean);
  const names = (w.options.stations || []).map((l) => String(l).trim()).filter(Boolean).map((l) => {
    const [n, u] = l.includes('|') ? [l.split('|')[0].trim(), l.split('|').slice(1).join('|').trim()] : ['', l];
    const m = /^https?:\/\/([^/:?#@]+)/i.exec(u.replace(/^[^@/]*@/, ''));
    return m ? n || m[1] : null;
  }).filter((n) => n && (!ids.length || ids.includes(n.toLowerCase())));
  if (!names.length) return msg('Add stations in the options (Name|stream url)');
  const on = (n) => n === d.playing && ['playing', 'connecting'].includes(d.status);
  if (w.options.view === 'carousel') {
    const n = names[0];
    return wrap(head(w, ctx, 'INTERNET RADIO', '') + `<div style="display:flex;gap:.4em;flex:1;align-items:stretch">${btn('‹')}<div class="pv-center" style="flex:6;border-radius:12px;padding:1em;display:flex;flex-direction:column;justify-content:center;background:${on(n) ? 'color-mix(in srgb,var(--pv-accent) 25%,transparent)' : 'color-mix(in srgb,var(--pv-fg) 12%,transparent)'}"><b style="font-size:1.6em">${ctx.esc(n)}</b><div class="pv-sub">${on(n) ? d.status : 'tap to play'}</div></div>${btn('›')}</div>`);
  }
  return wrap(head(w, ctx, 'INTERNET RADIO', '') + `<div style="display:flex;flex-wrap:wrap;gap:.4em">${names.map((n) => `<div style="flex:1 1 40%">${btn(ctx.esc(n), on(n))}</div>`).join('')}</div>`);
});
