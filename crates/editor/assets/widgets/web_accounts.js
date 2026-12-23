// Previews of the web-accounts widgets: mail, inbox, slack, trello, ha, ha-voice, hadash, mqtt,
// jellyfin, camera, bambu, klipper, octoprint.
import { registerPreview } from '/editor/render.js';

const msg = (text, bad) => `<div class="pv-center pv-sub${bad ? ' bad' : ''}">${text}</div>`;

/** The widget's first feed `data`, or `{ html }` with the message to show instead. */
function feedData(w, ctx, hint) {
  if (!ctx.feedIds.length) return { html: msg(ctx.esc(hint)) };
  const f = ctx.feed(ctx.feedIds[0]);
  if (!f) return { html: msg('Waiting for data...') };
  if (!f.ok) return { html: msg(ctx.esc(f.error || 'Error'), true) };
  return { data: f.data, f };
}

const list = (title, note, rows, ctx) => `<div style="flex:1;min-width:0;display:flex;flex-direction:column;overflow:hidden;font-size:min(9cqh,5cqw)">
  <div class="pv-label" style="display:flex;justify-content:space-between"><span>${ctx.esc(title)}</span><span>${ctx.esc(note || '')}</span></div>
  ${rows.join('') || '<div class="pv-sub" style="margin:auto">Nothing to show</div>'}</div>`;
const row = (left, right, sub, color) => `<div style="padding:.35em 0;border-bottom:1px solid color-mix(in srgb,var(--pv-fg) 10%,transparent)">
  <div style="display:flex;justify-content:space-between;gap:.6em"><b style="white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${left}</b><span style="white-space:nowrap;${color ? `color:${color}` : 'opacity:.7'}">${right ?? ''}</span></div>
  ${sub ? `<div class="pv-sub" style="font-size:.85em;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${sub}</div>` : ''}</div>`;
const age = (s) => (s < 60 ? 'now' : s < 3600 ? `${Math.floor(s / 60)}m` : s < 86400 ? `${Math.floor(s / 3600)}h` : `${Math.floor(s / 86400)}d`);
const BAD = '#ef4444', WARN = '#f59e0b', GOOD = '#22c55e';

registerPreview('truenas', (w, ctx) => {
  const {data:d,html} = feedData(w,ctx,'Set the NAS HTTPS address and API key in the widget settings');
  if (!d) return html;
  return list(w.options.server || d.host || 'NAS', w.options.show || 'overview', (d.rows || []).map(r => row(ctx.esc(r.name),ctx.esc(r.value),ctx.esc(r.detail),['Healthy','ONLINE','running'].includes(r.value) ? GOOD : null)),ctx);
});

registerPreview('mail', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, 'Add your IMAP accounts in the options'); if (!d) return html;
  const total = d.accounts.reduce((n, a) => n + (a.unseen || 0), 0);
  const rows = d.accounts.flatMap((a) => [
    row(ctx.esc(a.name), a.error ? '' : `<b style="color:var(--pv-accent)">${a.unseen}</b>`, a.error ? `<span style="color:${BAD}">${ctx.esc(a.error)}</span>` : ''),
    ...(w.options.folders !== false && !a.error ? (a.folders || []).map((f) => `<div class="pv-sub" style="display:flex;justify-content:space-between;padding-left:.8em"><span>${ctx.esc(f.name)}</span><span>${f.unseen ?? '?'}</span></div>`) : []),
  ]);
  return list('Mail', `${total} unread`, rows, ctx);
});

registerPreview('inbox', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, ''); if (!d) return html;
  const now = ctx.feed(ctx.feedIds[0]).t;
  const rows = d.items.slice(0, 8).map((i) => row(ctx.esc(i.title || i.text), age((now - i.t) / 1000), i.title ? ctx.esc(i.text) : '',
    i.level === 'error' ? BAD : i.level === 'warn' ? WARN : ''));
  return list('Notifications', d.items.length ? 'POST /api/notify' : '', rows, ctx);
});

registerPreview('slack', (w, ctx) => {
  const { data: d, html, f } = feedData(w, ctx, 'Store a Slack user token as a secret'); if (!d) return html;
  const rows = d.items.map((i) => row(`${ctx.esc(i.who)}${i.where ? ' · ' + ctx.esc(i.where) : ''}`, age(f.t / 1000 - i.ts), w.options.text ? ctx.esc(i.text) : ''));
  return list(`Slack ${d.team || ''}`, `${d.mentions} mentions · ${d.dms} DMs`, rows, ctx);
});

registerPreview('trello', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, 'Store a Trello key and token as secrets'); if (!d) return html;
  const today = new Date().toISOString().slice(0, 10), boards = (w.options.boards || '').split(',').map((s) => s.trim().toLowerCase()).filter(Boolean);
  const cards = d.cards.filter((c) => (!boards.length || boards.includes((c.board || '').toLowerCase())) && (w.options.showDone || !c.done) && (w.options.noDue !== false || c.due));
  const rows = cards.slice(0, 8).map((c) => {
    const day = c.due ? c.due.slice(0, 10) : '';
    return row(ctx.esc(c.name), day.slice(5), `${ctx.esc(c.board)} · ${ctx.esc(c.list)}`, day && day < today && !c.done ? BAD : day === today ? WARN : '');
  });
  return list('Tasks', `${cards.length} cards`, rows, ctx);
});

registerPreview('ha', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, 'Add entities and a token secret'); if (!d) return html;
  const on = (e) => ['on', 'open', 'unlocked', 'home', 'playing'].includes(e.state);
  const tiles = d.entities.map((e) => `<div style="flex:1 1 30%;min-width:0;border-radius:8px;padding:.5em .6em;background:${on(e) ? 'var(--pv-accent)' : 'color-mix(in srgb,var(--pv-fg) 14%,transparent)'};color:${on(e) ? '#fff' : 'inherit'}">
    <b style="display:block;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${ctx.esc(e.label)}</b><span style="opacity:.8">${ctx.esc(e.state)}${e.unit ? ' ' + ctx.esc(e.unit) : ''}</span></div>`).join('');
  return `<div style="flex:1;display:flex;flex-direction:column;gap:.4em;font-size:min(9cqh,5cqw);overflow:hidden">
    ${w.options.title ? `<div class="pv-label">${ctx.esc(w.options.title)}</div>` : ''}<div style="display:flex;flex-wrap:wrap;gap:.4em">${tiles}</div></div>`;
});

registerPreview('ha-voice', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, 'Set the Home Assistant address and token'); if (!d) return html;
  const last = d.last ? `<div><b>You:</b> ${ctx.esc(d.last.text)}</div><div style="color:var(--pv-accent)">${ctx.esc(d.last.reply)}</div>` : '<div class="pv-sub">Ask Home Assistant...</div>';
  const phrases = (w.options.phrases || '').split('\n').map((s) => s.trim()).filter(Boolean).slice(0, 4)
    .map((p) => `<span style="border-radius:99px;padding:.2em .8em;background:color-mix(in srgb,var(--pv-fg) 14%,transparent)">${ctx.esc(p)}</span>`).join('');
  return `<div style="flex:1;display:flex;flex-direction:column;gap:.5em;font-size:min(9cqh,5cqw)"><div class="pv-label">${ctx.esc(w.options.title || 'Home Assistant voice')}${d.reachable ? '' : ' · unreachable'}</div>
    <div style="flex:1;overflow:hidden">${last}</div><div style="display:flex;flex-wrap:wrap;gap:.4em">${w.options.control ? '<span style="border-radius:99px;padding:.2em .8em;background:var(--pv-accent);color:#fff">Type...</span>' + phrases : '<span class="pv-sub">requests are off</span>'}</div></div>`;
});

registerPreview('hadash', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, 'Set the Home Assistant address'); if (!d) return html;
  return `<div class="pv-center"><div class="pv-label">Home Assistant</div><div class="pv-big" style="font-size:min(22cqh,10cqw);color:${d.reachable ? GOOD : BAD}">${d.reachable ? 'Online' : 'Unreachable'}</div>
    <div class="pv-sub">${ctx.esc(d.host)}</div><div class="pv-sub">The phone panel cannot show web pages</div></div>`;
});

registerPreview('mqtt', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, 'Set the broker and subscriptions (key=topic)'); if (!d) return html;
  const keys = (w.options.keys || '').split(',').map((s) => s.trim()).filter(Boolean);
  const rows = Object.entries(d.values).filter(([k]) => !keys.length || keys.includes(k)).map(([k, v]) => row(ctx.esc(k), `<b>${ctx.esc(v.value)}</b>`, ''));
  const acts = w.options.control ? (w.options.actions || '').split('\n').map((l) => l.split('|')).filter((f) => f.length >= 4)
    .map((f) => `<span style="border-radius:99px;padding:.2em .8em;background:var(--pv-accent);color:#fff">${ctx.esc((f[1] || f[0]).trim())}</span>`).join(' ') : '';
  return `<div style="flex:1;display:flex;flex-direction:column;overflow:hidden">${list(w.options.title || 'MQTT', d.connected ? 'connected' : (d.error || 'offline'), rows, ctx)}<div>${acts}</div></div>`;
});

registerPreview('jellyfin', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, 'Set the server address and an API key secret'); if (!d) return html;
  const poster = (i) => `<div style="flex:none;height:100%;aspect-ratio:2/3;border-radius:5px;overflow:hidden;background:color-mix(in srgb,var(--pv-fg) 14%,transparent)">
    ${d.posters[i.id] ? `<img style="width:100%;height:100%;object-fit:cover" src="data:image/jpeg;base64,${d.posters[i.id]}">` : ''}</div>`;
  const section = (label, items) => (items.length ? `<div class="pv-label">${label}</div><div style="display:flex;gap:.4em;height:34cqh;overflow:hidden">${items.slice(0, w.options.limit || 8).map(poster).join('')}</div>` : '');
  const playing = w.options.playing !== false ? d.playing.slice(0, 2).map((p) => row(`${p.paused ? '‖' : '▶'} ${ctx.esc(p.series ? p.series + ' - ' : '')}${ctx.esc(p.name)}`, '', `${ctx.esc(p.user)} on ${ctx.esc(p.device)}`)).join('') || '<div class="pv-sub">Nothing is playing</div>' : '';
  return `<div style="flex:1;display:flex;flex-direction:column;gap:.3em;overflow:hidden;font-size:min(9cqh,5cqw)"><div class="pv-label">Jellyfin</div>${playing}
    ${w.options.resume !== false ? section('Continue watching', d.resume) : ''}${w.options.latest !== false ? section('Latest', d.latest) : ''}</div>`;
});

registerPreview('camera', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, "Set the camera's snapshot or MJPEG address"); if (!d) return html;
  return `<div style="position:relative;flex:1;border-radius:6px;overflow:hidden;background:#000"><img style="width:100%;height:100%;object-fit:${w.options.fit === 'contain' ? 'contain' : 'cover'}" src="data:image/jpeg;base64,${d.jpeg}">
    ${w.options.caption ? `<div style="position:absolute;left:0;right:0;bottom:0;padding:.3em .6em;background:#0009;color:#fff;font-size:min(8cqh,5cqw)">${ctx.esc(w.options.caption)}</div>` : ''}</div>`;
});

const stateText = (s) => ({ printing: 'Printing', running: 'Printing', paused: 'Paused', pause: 'Paused', standby: 'Idle', idle: 'Idle', operational: 'Idle', complete: 'Done', finish: 'Done', error: 'Error', failed: 'Error' }[String(s).toLowerCase()] || s);
const printer = (brand) => (w, ctx) => {
  const { data: d, html } = feedData(w, ctx, 'Set the printer address and key'); if (!d) return html;
  const st = stateText(d.state), active = st === 'Printing' || st === 'Paused';
  const pct = d.progress == null ? '' : `${Math.round(d.progress * 100)}%`;
  const rem = d.remaining_s != null && active ? `${Math.floor(d.remaining_s / 3600) ? Math.floor(d.remaining_s / 3600) + 'h ' : ''}${Math.round(d.remaining_s % 3600 / 60)}m left` : '';
  const temps = w.options.temps !== false ? d.temps.map((t) => `<div><div class="pv-sub">${ctx.esc(t.label)}</div><b>${Math.round(t.cur)}${t.target > 0 ? '/' + Math.round(t.target) : ''}°</b></div>`).join('') : '';
  return `<div style="flex:1;display:flex;flex-direction:column;gap:.3em;font-size:min(9cqh,5cqw);overflow:hidden">
    <div class="pv-label">${ctx.esc(w.options.printer || brand)}</div>
    <div style="display:flex;justify-content:space-between;align-items:baseline"><b style="font-size:1.4em">${st}</b><b style="font-size:1.8em">${pct}</b></div>
    ${d.progress != null ? `<div class="pv-bar" style="height:.5em"><i style="width:${Math.round(d.progress * 100)}%"></i></div>` : ''}
    ${w.options.file !== false && d.file ? `<div class="pv-sub" style="white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${ctx.esc(d.file)}</div>` : ''}
    <div>${rem}${d.layer && d.total_layers ? ` · layer ${d.layer}/${d.total_layers}` : ''}</div>
    <div style="display:flex;gap:1em;margin-top:auto">${temps}</div></div>`;
};
registerPreview('klipper', printer('Klipper'));
registerPreview('octoprint', printer('OctoPrint'));
registerPreview('bambu', printer('Bambu Lab'));
