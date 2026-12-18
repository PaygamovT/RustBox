// Previews of the "deck-control" group (Control Deck). Feeds: deck-jobs, deck-services:<items>,
// deck-plans, deck-desktops (see crates/agent/src/providers/deck_control.rs). Nothing here ever runs
// anything: previews only show the configured lines and the last known state.
import { registerPreview } from '/editor/render.js';

const note = (c, t) => `<div class="pv-center pv-sub">${c.esc(t)}</div>`;
const lines = (w, k) => (Array.isArray(w.options[k]) ? w.options[k] : []);
const feedOf = (c, prefix) => {
  const id = c.feedIds.find((i) => i === prefix || i.startsWith(prefix + ':'));
  const f = id ? c.feed(id) : null;
  return f && f.ok ? f.data : null;
};
// same rule as the agent: fields per line and the required field
const shape = (type) => (type === 'snippets' ? [3, 2] : type === 'workflow-runner' ? [4, 1] : [3, 1]);
const items = (w) => {
  const [n, need] = shape(w.type);
  return lines(w, 'items')
    .map((l) => { const p = l.split('|'); return [...p.slice(0, n - 1), p.slice(n - 1).join('|')].map((x) => x.trim()); })
    .filter((p) => p[need])
    .slice(0, 24);
};
const cap = (c, icon, label, sub, tone) => {
  const col = { ok: '#34d399', fail: '#ef4444', running: 'var(--pv-accent)', active: 'var(--pv-accent)' }[tone];
  return `<div style="background:rgba(127,127,127,.2);${col ? `box-shadow:inset 0 0 0 2px ${col};` : ''}border-radius:10px;display:flex;flex-direction:column;align-items:center;justify-content:center;padding:8px;min-height:44px;text-align:center">
    ${icon ? `<div style="font-size:22px">${c.esc(icon)}</div>` : ''}<div class="pv-sub" style="color:inherit;font-weight:600">${c.esc(label)}</div>${sub ? `<div class="pv-sub">${c.esc(sub)}</div>` : ''}</div>`;
};
const grid = (cols, cells) => `<div style="display:grid;grid-template-columns:repeat(${cols},1fr);gap:6px;height:100%;align-content:start">${cells.join('')}</div>`;
const jobOf = (c, w, i) => { const d = feedOf(c, 'deck-jobs'); return d && d.jobs ? d.jobs[`${w.id}:${i}`] : null; };

const SAFE = 'Only the lines listed in the settings can run';
const gridKinds = { 'app-dock': 3, hotkeys: 3, 'macro-pad': 3, 'script-pad': 3, 'project-launcher': 2, 'display-profiles': 2, 'window-layouts': 2, 'midi-pad': 4, 'osc-pad': 3 };
for (const [type, defCols] of Object.entries(gridKinds)) {
  registerPreview(type, (w, c) => {
    const it = items(w);
    if (!it.length) return note(c, `No lines yet. ${SAFE}.`);
    const cols = Math.max(1, Math.min(8, Number(w.options.columns) || defCols));
    return grid(cols, it.map((p, i) => {
      const j = jobOf(c, w, i);
      const tone = j ? ({ running: 'running', ok: 'ok', fail: 'fail' }[j.state]) : '';
      return cap(c, p[2] || '', p[0], '', tone);
    }));
  });
}
// snippets keep the icon in field 1 (label | icon | text): fix the cell content
registerPreview('snippets', (w, c) => {
  const it = items(w);
  if (!it.length) return note(c, `No snippets yet. ${SAFE}.`);
  return grid(Math.max(1, Number(w.options.columns) || 2), it.map((p) => cap(c, p[1], p[0], w.options.hideText === false ? p[2].slice(0, 24) : '', '')));
});

for (const type of ['task-runner', 'workflow-runner']) {
  registerPreview(type, (w, c) => {
    const it = items(w);
    if (!it.length) return note(c, `No lines yet. ${SAFE}.`);
    return `<div style="display:flex;flex-direction:column;gap:5px">${it.map((p, i) => {
      const j = jobOf(c, w, i);
      const tone = j ? ({ running: 'running', ok: 'ok', fail: 'fail' }[j.state]) : '';
      const sub = j ? (j.state === 'running' ? 'running...' : j.state === 'ok' ? 'done' : `failed${j.code != null ? ` (code ${j.code})` : ''}`) : (type === 'workflow-runner' ? `${p[1]} \u00b7 ${p[2]}` : p[1]);
      return cap(c, type === 'task-runner' ? '\ud83d\udee0' : '\ud83d\udc19', p[0], sub, tone);
    }).join('')}</div>`;
  });
}

registerPreview('dev-servers', (w, c) => {
  const it = items(w);
  if (!it.length) return note(c, `No servers yet. ${SAFE}.`);
  const run = w.options.customColors ? w.options.runningColor : '#34d399';
  const stop = w.options.customColors ? w.options.stoppedColor : '#94a3b8';
  const cell = (p, i) => {
    const j = jobOf(c, w, i);
    const on = j && j.state === 'running';
    return `<div style="background:rgba(127,127,127,.2);box-shadow:inset 0 0 0 2px ${on ? run : stop};border-radius:10px;padding:8px;display:flex;flex-direction:column;justify-content:center;text-align:center">
      <div style="font-size:20px">\ud83d\udcbb</div><b>${c.esc(p[0])}</b><div class="pv-sub">${on ? 'running - tap to stop' : 'stopped'}</div></div>`;
  };
  return w.options.layout === 'list'
    ? `<div style="display:flex;flex-direction:column;gap:5px">${it.map(cell).join('')}</div>`
    : grid(2, it.map(cell));
});

registerPreview('services', (w, c) => {
  const it = items(w);
  if (!it.length) return note(c, `No services yet. ${SAFE}.`);
  const d = feedOf(c, 'deck-services');
  if (d && d.supported === false) return note(c, 'services: Windows only');
  const allow = !!w.options.allowStop;
  return `<div style="display:flex;flex-direction:column;gap:5px">${it.map((p) => {
    const s = d && d.services ? d.services.find((x) => x.name === p[1]) : null;
    const st = s ? s.state : '...';
    return `<div style="background:rgba(127,127,127,.2);${st === 'running' ? 'box-shadow:inset 0 0 0 2px #34d399;' : ''}border-radius:10px;padding:6px 10px;display:flex;justify-content:space-between;align-items:center">
      <div><b>${c.esc(p[0])}</b><div class="pv-sub">${c.esc(st)}</div></div><div>\u25b6${allow ? ' \u25a0 \u21bb' : ''}</div></div>`;
  }).join('')}</div>`;
});

registerPreview('desktops', (w, c) => {
  const n = Math.max(2, Math.min(9, Number(w.options.count) || 4));
  const d = feedOf(c, 'deck-desktops');
  if (d && d.supported === false) return note(c, 'desktops: Windows only');
  const cur = d && d.current != null ? d.current : -1;
  return grid(n, Array.from({ length: n }, (_, i) => cap(c, '', String(i + 1), '', i === cur ? 'active' : '')));
});

registerPreview('power-plans', (w, c) => {
  const d = feedOf(c, 'deck-plans');
  if (!d) return note(c, 'waiting for the computer...');
  if (d.supported === false) return note(c, 'power plans: Windows only');
  const only = lines(w, 'plans').map((x) => x.trim().toLowerCase()).filter(Boolean);
  const list = (d.plans || []).filter((p) => !only.length || only.includes(p.name.toLowerCase()));
  return `<div style="display:flex;flex-direction:column;gap:5px">${list.map((p) => cap(c, p.active ? '\u2714' : '\u26a1', p.name, p.active ? 'active' : '', p.active ? 'active' : '')).join('')}</div>`;
});

registerPreview('system-keys', (w, c) => {
  const b = [];
  if (w.options.showLock !== false) b.push(cap(c, '\ud83d\udd12', 'Lock', '', ''));
  if (w.options.showDisplayOff !== false) b.push(cap(c, '\ud83d\udda5', 'Displays off', '', ''));
  return b.length ? grid(b.length, b) : note(c, 'Turn a button on in the settings');
});

registerPreview('power-controls', (w, c) => {
  if (!w.options.enabled) return note(c, 'Power actions are off. Allow them in the widget settings.');
  const b = [];
  if (w.options.showSleep !== false) b.push(cap(c, '\ud83c\udf19', 'Sleep', '', ''));
  if (w.options.showHibernate) b.push(cap(c, '\u2744', 'Hibernate', '', ''));
  if (w.options.showRestart !== false) b.push(cap(c, '\u21bb', 'Restart', '', ''));
  if (w.options.showShutdown !== false) b.push(cap(c, '\u23fb', 'Shut down', '', ''));
  b.push(cap(c, '\u2716', 'Cancel', '', ''));
  return grid(Math.min(5, b.length), b) + '<div class="pv-sub" style="margin-top:4px">Every button asks for a second tap.</div>';
});
