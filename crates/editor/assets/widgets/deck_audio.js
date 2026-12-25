// Previews of the "deck-audio" group (Control Deck): audio-mixer, app-volume, device-volume,
// audio-balance, equalizer, audio-meter, panic-mute, mics-camera-off, microphone, audio-inputs,
// audio-outputs, audio-devices, push-to-talk, audio-profiles, audio-ducking, brightness, pc-listen,
// audio-routing, external-mixer. Feeds: audio-devices, audio-sessions, audio-meter, audio-duck:N,
// audio-brightness, audio-eq, audio-ext (see crates/agent/src/providers/deck_audio.rs).
import { t, currentLang } from '/editor/i18n.js';
import { registerPreview } from '/editor/render.js';

const feedOf = (c, prefix) => {
  const id = c.feedIds.find((i) => i === prefix || i.startsWith(prefix + ':'));
  const f = id ? c.feed(id) : null;
  return f && f.ok ? f.data : null;
};
const note = (c, t) => `<div class="pv-center pv-sub">${c.esc(t)}</div>`;
const lines = (w, k) => (Array.isArray(w.options[k]) ? w.options[k] : []);
const title = (c, w) => (w.options.title ? `<div class="pv-label">${c.esc(w.options.title)}</div>` : '');
const bar = (pct, muted) => `<div style="height:8px;border-radius:4px;background:rgba(127,127,127,.3)"><div style="height:8px;width:${Math.max(0, Math.min(100, pct))}%;border-radius:4px;background:${muted ? 'rgba(127,127,127,.7)' : 'var(--pv-accent)'}"></div></div>`;
const row = (c, label, pct, muted, peak) => `<div style="margin:5px 0"><div style="display:flex;justify-content:space-between"><b>${c.esc(label)}</b><span class="pv-sub">${muted ? 'mute' : pct + '%'}</span></div>${bar(pct, muted)}${peak == null ? '' : `<div style="height:3px;margin-top:2px;width:${peak}%;background:#3dd668;border-radius:2px"></div>`}</div>`;
const get = (c) => {
  const d = feedOf(c, 'audio-devices');
  if (!d) return [null, note(c, 'waiting for audio...')];
  if (d.supported === false) return [null, note(c, 'Windows only')];
  return [d, ''];
};
const pick = (list, sel) => {
  sel = (sel || '').trim().toLowerCase();
  if (!sel) return list.find((d) => d.console) || list.find((d) => d.media) || list[0];
  return list.find((d) => d.id.toLowerCase() === sel) || list.find((d) => d.name.toLowerCase().includes(sel));
};
const label = (w, name) => {
  const low = name.toLowerCase();
  for (const l of lines(w, 'labels')) {
    const [k, v] = l.split('=').map((x) => x.trim());
    if (k && v && low.includes(k.toLowerCase())) return v;
  }
  return name;
};
const wrap = (c, w, body) => {
  const key = { 'audio-inputs': 'p.audio.in', 'audio-outputs': 'p.audio.out', 'audio-mixer': 'p.mixer', brightness: 'p.light' }[w.type];
  const head = title(c, w) || (key ? `<b>${c.esc(t(key))}</b>` : '');
  return `<div class="pv-audio">${head}<div>${body || (currentLang() === 'ru' ? 'Нет устройств' : 'No devices')}</div></div>`;
};

for (const kind of ['audio-mixer', 'app-volume']) {
  registerPreview(kind, (w, c) => {
    const d = feedOf(c, 'audio-sessions');
    if (!d) return note(c, 'waiting for audio...');
    if (d.supported === false) return note(c, 'Windows only');
    const pin = (w.options.application || '').trim().toLowerCase().replace(/\.exe$/, '');
    const rows = d.sessions.filter((s) => !pin || s.app.toLowerCase() === pin);
    // the volume of the PC itself comes first
    const master = !pin && d.master ? [row(c, t('p.volume.master'), d.master.volume, d.master.muted, d.master.peak)] : [];
    if (!rows.length && !master.length) return note(c, 'No application is playing sound');
    return wrap(c, w, [...master, ...rows.map((s) => row(c, s.app === 'System sounds' ? t('p.volume.system') : s.app, s.volume, s.muted, s.peak))].join(''));
  });
}

registerPreview('device-volume', (w, c) => {
  const [d, msg] = get(c);
  if (!d) return msg;
  const dev = pick(d.outputs, w.options.device);
  return dev ? wrap(c, w, row(c, dev.name, dev.volume, dev.muted, dev.peak)) : note(c, 'Output is not present');
});

registerPreview('audio-balance', (w, c) => {
  const [d, msg] = get(c);
  if (!d) return msg;
  const dev = pick(d.outputs, w.options.device);
  if (!dev) return note(c, 'Output is not present');
  if (dev.left == null) return note(c, 'No separate left and right channels');
  return wrap(c, w, row(c, 'Left', dev.left, false) + row(c, 'Right', dev.right, false));
});

registerPreview('microphone', (w, c) => {
  const [d, msg] = get(c);
  if (!d) return msg;
  const dev = pick(d.inputs, w.options.device);
  if (!dev) return note(c, 'Microphone is not present');
  if (w.options.layout === 'classic' || !w.options.layout) return wrap(c, w, row(c, dev.name, dev.volume, dev.muted, dev.peak));
  return `<div class="pv-center"><div class="pv-big" style="font-size:34cqmin">${dev.muted ? '🚫' : '🎙️'}</div><div class="pv-sub">${dev.muted ? 'Muted - tap to talk' : 'Live - tap to mute'}</div></div>`;
});

registerPreview('audio-meter', (w, c) => {
  const [d, msg] = get(c);
  if (!d) return msg;
  const dev = w.options.device ? pick(d.outputs, w.options.device) || pick(d.inputs, w.options.device) : pick(d.outputs, '');
  return dev ? wrap(c, w, `<div class="pv-sub">${c.esc(dev.name)}</div>${bar(dev.peak)}`) : note(c, 'Device is not present');
});

const bigButton = (c, on, big, small) => `<div class="pv-center"><div style="width:90%;padding:12px 0;border-radius:14px;text-align:center;background:${on ? '#d63b2f' : 'rgba(127,127,127,.25)'};color:${on ? '#fff' : 'inherit'}"><b>${big}</b></div><div class="pv-sub">${c.esc(small)}</div></div>`;
registerPreview('panic-mute', (w, c) => {
  const [d, msg] = get(c);
  if (!d) return msg;
  const on = d.panic || [...d.outputs, ...d.inputs].every((x) => x.muted);
  return bigButton(c, on, on ? 'MUTED' : 'MUTE ALL', on ? 'Tap to restore' : 'Speakers and microphones');
});
registerPreview('mics-camera-off', (w, c) => {
  const [d, msg] = get(c);
  if (!d) return msg;
  const on = d.inputs.length > 0 && d.inputs.every((x) => x.muted);
  return bigButton(c, on, on ? 'MICS OFF' : 'MICS OFF?', 'Camera: not available');
});

registerPreview('push-to-talk', (w, c) => {
  const [d, msg] = get(c);
  if (!d) return msg;
  const dev = pick(d.inputs, w.options.device);
  if (!dev) return note(c, 'Microphone is not present');
  return `<div class="pv-center"><div style="width:56px;height:56px;border-radius:50%;background:rgba(127,127,127,.3);display:flex;align-items:center;justify-content:center;font-size:26px">🎙️</div><div class="pv-sub">Hold to talk</div></div>`;
});

const choices = (c, w, list, filterKey, kind) => {
  const f = lines(w, filterKey).map((s) => s.trim().toLowerCase()).filter(Boolean);
  const role = w.options.role || 'all';
  const on = (x) => (role === 'media' ? x.media : role === 'communications' ? x.comms : role === 'console' ? x.console : x.console || x.media || x.comms);
  return list
    .filter((x) => !f.length || f.some((s) => x.name.toLowerCase().includes(s)))
    .map((x) => `<div style="padding:5cqmin;margin:3cqmin 0;overflow:hidden;white-space:nowrap;text-overflow:ellipsis;border-radius:8px;background:${on(x) ? 'color-mix(in srgb,var(--pv-accent) 28%,transparent)' : 'rgba(127,127,127,.2)'}">${on(x) ? '● ' : '○ '}${c.esc(label(w, x.name))}</div>`)
    .join('');
};
registerPreview('audio-outputs', (w, c) => {
  const [d, msg] = get(c);
  return d ? wrap(c, w, choices(c, w, d.outputs, 'devices')) : msg;
});
registerPreview('audio-inputs', (w, c) => {
  const [d, msg] = get(c);
  return d ? wrap(c, w, choices(c, w, d.inputs, 'devices')) : msg;
});
registerPreview('audio-devices', (w, c) => {
  const [d, msg] = get(c);
  if (!d) return msg;
  return wrap(c, w, `<div class="pv-sub">Outputs</div>${choices(c, w, d.outputs, 'outputDevices')}<div class="pv-sub">Microphones</div>${choices(c, w, d.inputs, 'inputDevices')}`);
});

registerPreview('audio-profiles', (w, c) => {
  const names = lines(w, 'profiles').map((l) => l.split('|')[0].trim()).filter(Boolean);
  if (!names.length) return note(c, 'Add profiles in the widget settings');
  return wrap(c, w, `<div style="display:grid;grid-template-columns:repeat(2,1fr);gap:6px">${names.map((n) => `<div style="padding:10px;text-align:center;border-radius:8px;background:rgba(127,127,127,.25)">${c.esc(n)}</div>`).join('')}</div>`);
});

registerPreview('audio-ducking', (w, c) => {
  const d = feedOf(c, 'audio-duck');
  if (!d) return note(c, 'waiting for audio...');
  if (d.supported === false) return note(c, 'Windows only');
  return `<div class="pv-center"><div class="pv-big">${d.active ? '🔉' : '🎙️'}</div><div class="pv-sub">${d.active ? `Ducking to ${d.level}%` : 'Waiting for the microphone'}</div></div>`;
});

registerPreview('brightness', (w, c) => {
  const d = feedOf(c, 'audio-brightness');
  if (!d) return note(c, 'waiting for monitors...');
  if (d.supported === false) return note(c, 'Windows only');
  const sel = (w.options.device || '').trim().toLowerCase();
  const rows = d.monitors.filter(m => !sel || m.id.toLowerCase() === sel || m.name.toLowerCase().includes(sel));
  const ru = currentLang() === 'ru';
  const displayName = m => m.id === 'panel' ? (ru ? 'Ноутбук' : 'Built-in') :
    m.name.startsWith('Generic') ? (ru ? 'Внешний' : 'External') : m.name;
  return rows.length ? `<div class="pv-audio pv-brightness">
    ${title(c,w) || `<b>${c.esc(t('p.light'))}</b>`}
    ${rows.map(m => `<div class="pv-display"><div class="pv-display-info"><b>${c.esc(displayName(m))}</b><span>${m.level}%</span></div><div class="pv-bar"><i style="width:${m.level}%"></i></div></div>`).join('')}
  </div>` : note(c, ru ? 'Нет доступных экранов' : 'No controllable displays');
});

registerPreview('equalizer', (w, c) => {
  const d = feedOf(c, 'audio-eq');
  if (!d) return note(c, 'waiting for audio...');
  if (d.supported === false) return note(c, 'Windows only');
  const cols = d.gains.map((g, i) => `<div style="flex:1;text-align:center"><div style="height:60px;position:relative;margin:0 auto;width:8px;border-radius:4px;background:rgba(127,127,127,.3)"><div style="position:absolute;bottom:${((g + 12) / 24) * 100}%;left:-3px;width:14px;height:6px;border-radius:3px;background:var(--pv-accent)"></div></div><div class="pv-sub" style="font-size:9px">${d.freqs[i] >= 1000 ? d.freqs[i] / 1000 + 'k' : d.freqs[i]}</div></div>`).join('');
  return wrap(c, w, `<div style="display:flex;gap:2px">${cols}</div><div class="pv-sub">${d.installed ? 'Equalizer APO found' : 'Equalizer APO not found: gains are saved only'}</div>`);
});

const tile = (label) => `<div style="flex:1;display:flex;align-items:center;justify-content:center;border-radius:10px;background:rgba(127,127,127,.25);font-weight:700">${label}</div>`;
registerPreview('pc-listen', (w, c) => wrap(c, w, `<div style="display:flex;height:80%">${tile('Speaker')}</div>`));
registerPreview('phone-audio', (w, c) => {
  const ru = currentLang() === 'ru', which = w.options?.buttons, small = Math.min(w.w, w.h) < 2;
  const button = (path, name, col) => `<div style="flex:1;min-width:0;min-height:0;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:4cqh;border-radius:8px;background:color-mix(in srgb,${col} 14%,transparent)">` +
    `<svg viewBox="0 0 24 24" fill="none" stroke="${col}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" style="height:${small ? 'min(46%,46cqw)' : '40%'}">${path}</svg>${small ? '' : `<b style="font-size:min(11cqh,5cqw)">${name}</b>`}</div>`;
  const speaker = button('<path d="M4 9.5h3.5L12 5v14l-4.500-4.500H4zM15.500 9a4 4 0 0 1 0 6M18 6.500a8 8 0 0 1 0 11"/>', ru ? 'Динамик' : 'Speaker', '#2dd4bf');
  const mic = button('<path d="M9.500 6a2.500 2.500 0 0 1 5 0v5a2.500 2.500 0 0 1-5 0zM6 11a6 6 0 0 0 12 0M12 17v4M4.500 20 20 3.500"/>', ru ? 'Микрофон' : 'Microphone', '#f05050');
  return `<div style="flex:1;display:flex;flex-direction:${w.h > w.w ? 'column' : 'row'};gap:6px;min-width:0;height:100%">${which === 'mic' ? '' : speaker}${which === 'speaker' ? '' : mic}</div>`;
});

registerPreview('audio-routing', (w, c) => {
  const rows = lines(w, 'routes').map((l) => l.split('|').map((x) => x.trim())).filter((p) => p[0] && p[1]);
  if (!rows.length) return note(c, 'Add routes in the widget settings');
  return wrap(c, w, rows.map((p) => `<div style="padding:5cqmin;margin:3cqmin 0;overflow:hidden;white-space:nowrap;text-overflow:ellipsis;border-radius:8px;background:rgba(127,127,127,.2)"><b>${c.esc(p[0])}</b> <span class="pv-sub">&gt; ${c.esc(p[1])}</span></div>`).join('') + '<div class="pv-sub">Display only</div>');
});

registerPreview('external-mixer', (w, c) => {
  const d = feedOf(c, 'audio-ext');
  if (!d) return note(c, 'waiting for audio...');
  if (d.supported === false) return note(c, 'Windows only');
  return wrap(c, w, `<div>Voicemeeter: <b>${d.voicemeeter ? 'found' : 'not found'}</b></div><div>VB-Audio Cable: <b>${d.vb_cable ? 'found' : 'not found'}</b></div><div class="pv-sub">Strips cannot be controlled (remote API not included)</div>`);
});
