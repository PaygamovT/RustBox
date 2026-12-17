// Previews of the "media-input" group: media, lyrics, volume, spectrum, shortcuts, button, trackpad,
// clipboard, command, app-console. Feeds: media, media-art, volume, spectrum:N, lyrics:true, clipboard:true,
// command:secs:cmd, fgapp (see crates/agent/src/providers/media_input.rs).
import { registerPreview } from '/editor/render.js';

const feedOf = (c, prefix) => {
  const id = c.feedIds.find((i) => i === prefix || i.startsWith(prefix + ':'));
  const f = id ? c.feed(id) : null;
  return f && f.ok ? f.data : null;
};
const note = (c, t) => `<div class="pv-center pv-sub">${c.esc(t)}</div>`;
const mmss = (ms) => { const s = Math.max(0, Math.floor(ms / 1000)); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`; };
const lines = (w, k) => (Array.isArray(w.options[k]) ? w.options[k] : []);
const items = (w) => lines(w, 'items').map((l) => l.split('|').map((x) => x.trim())).filter((p) => p[0] !== undefined && p[1]);
const keycap = (c, icon, label) => `<div style="background:rgba(127,127,127,.2);border-radius:10px;display:flex;flex-direction:column;align-items:center;justify-content:center;padding:8px;min-height:44px">
  ${icon ? `<div style="font-size:22px">${c.esc(icon)}</div>` : ''}<div class="pv-sub">${c.esc(label)}</div></div>`;

registerPreview('media', (w, c) => {
  const m = feedOf(c, 'media');
  if (!m) return note(c, 'waiting for media...');
  if (m.supported === false) return note(c, 'media: Windows only');
  if (!m.active) return note(c, 'Nothing is playing');
  const art = feedOf(c, 'media-art');
  const img = art && art.jpeg ? `<img src="data:image/jpeg;base64,${art.jpeg}" style="height:100%;aspect-ratio:1;object-fit:${w.options.artworkFit === 'fit' ? 'contain' : 'cover'};border-radius:8px">` : '<div style="height:100%;aspect-ratio:1;background:rgba(127,127,127,.25);border-radius:8px"></div>';
  const pct = m.dur_ms ? Math.round(100 * (m.pos_ms || 0) / m.dur_ms) : 0;
  return `<div style="display:flex;gap:10px;height:100%">${img}<div style="flex:1;min-width:0;display:flex;flex-direction:column;justify-content:space-around">
    <div><b>${c.esc(m.title)}</b><div class="pv-sub">${c.esc(m.artist || m.app)}</div></div>
    <div><div style="height:5px;border-radius:3px;background:rgba(127,127,127,.3)"><div style="height:5px;width:${pct}%;border-radius:3px;background:var(--pv-accent)"></div></div>
    <div class="pv-sub">${mmss(m.pos_ms || 0)} / ${mmss(m.dur_ms || 0)}</div></div>
    <div style="text-align:center;font-size:20px">\u23ee &nbsp; ${m.status === 'playing' ? '\u23f8' : '\u25b6'} &nbsp; \u23ed</div></div></div>`;
});

registerPreview('lyrics', (w, c) => {
  if (!w.options.lookup) return note(c, 'Turn on the LRCLIB lookup in the widget settings');
  const l = feedOf(c, 'lyrics');
  if (!l) return note(c, 'Looking for lyrics...');
  if (!l.found) return note(c, l.instrumental ? 'Instrumental' : 'No lyrics found');
  const rows = (l.synced && l.synced.length ? l.synced.map((x) => x[1]) : l.plain || []).slice(0, 6);
  return `<div class="pv-center">${rows.map((t, i) => `<div class="pv-sub"${i === 1 ? ' style="font-weight:700;color:inherit"' : ''}>${c.esc(t)}</div>`).join('')}</div>`;
});

registerPreview('volume', (w, c) => {
  const v = feedOf(c, 'volume');
  if (!v) return note(c, 'waiting for volume...');
  if (v.supported === false) return note(c, 'volume: Windows only');
  return `<div class="pv-center"><div class="pv-big">${v.muted ? '\ud83d\udd07' : '\ud83d\udd0a'} ${v.level}<span class="pv-unit">%</span></div>
    <div style="height:6px;border-radius:3px;background:rgba(127,127,127,.3);width:80%"><div style="height:6px;width:${v.level}%;border-radius:3px;background:var(--pv-accent)"></div></div></div>`;
});

registerPreview('spectrum', (w, c) => {
  const s = feedOf(c, 'spectrum');
  if (!s) return note(c, 'waiting for audio...');
  if (s.supported === false) return note(c, 'spectrum: Windows only');
  const f = (s.frames && s.frames[s.frames.length - 1]) || [];
  return `<div style="display:flex;align-items:flex-end;gap:2px;height:100%">${f.map((v) => `<div style="flex:1;height:${Math.max(2, v / 2.55)}%;background:var(--pv-accent);border-radius:2px"></div>`).join('')}</div>`;
});

registerPreview('shortcuts', (w, c) => {
  const it = items(w);
  if (!it.length) return note(c, 'Add shortcuts: Label | keys:ctrl+m | icon');
  return `<div style="display:grid;grid-template-columns:repeat(${Math.min(it.length, w.options.columns || 4)},1fr);gap:6px">${it.map((p) => keycap(c, p[2] || '', p[0])).join('')}</div>`;
});

registerPreview('button', (w, c) => {
  if (!w.options.action) return note(c, 'Set an action in the widget settings');
  return keycap(c, w.options.icon || '', w.options.showLabel === false ? '' : (w.options.label || ''));
});

registerPreview('trackpad', (w, c) => `<div class="pv-center pv-sub">${w.options.control ? 'Trackpad: drag, tap, hold to drag' : 'Mouse control is off'}</div>`);

registerPreview('clipboard', (w, c) => {
  const title = w.options.title ?? 'Clipboard';
  if (!w.options.record) return note(c, 'Recording is off');
  const d = feedOf(c, 'clipboard');
  const rows = (d && d.items) || [];
  if (!rows.length) return note(c, 'Nothing copied yet');
  return `<div><b>${c.esc(title)}</b>${rows.slice(0, 6).map((t) => `<div class="pv-sub" style="background:rgba(127,127,127,.2);border-radius:6px;padding:3px 6px;margin-top:3px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${c.esc(t)}</div>`).join('')}</div>`;
});

registerPreview('command', (w, c) => {
  const d = feedOf(c, 'command');
  if (!d) return note(c, 'waiting for the command...');
  return `<div><b>${c.esc(w.options.title ?? 'Command')}</b><pre style="margin:4px 0 0;white-space:pre-wrap;${d.error ? 'color:#ff5c5c' : ''}">${c.esc(d.error || d.output || '')}</pre></div>`;
});

registerPreview('app-console', (w, c) => {
  const f = feedOf(c, 'fgapp');
  const exe = ((f && f.exe) || '').toLowerCase();
  const ps = lines(w, 'profiles').map((l) => { const i = l.indexOf(':'); return i > 0 ? [l.slice(0, i).trim().toLowerCase(), l.slice(i + 1)] : null; }).filter(Boolean);
  const p = ps.find((x) => x[0] === exe) || ps.find((x) => x[0] === '*');
  if (!p) return note(c, `${exe || 'app'}: no keys configured`);
  const keys = p[1].split(';').map((s) => s.split('=')[0].trim()).filter((k) => k && k.toLowerCase() !== 'dial');
  return `<div><div class="pv-sub">${c.esc(exe)}</div><div style="display:grid;grid-template-columns:repeat(3,1fr);gap:6px">${keys.map((k) => keycap(c, '', k)).join('')}</div></div>`;
});
