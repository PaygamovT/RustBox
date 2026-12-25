// Previews of the `time` widget group (clock, analog, worldclock, wordclock, calendar, agenda,
// nextup, progress, countdown, prayer-times, pomodoro, focushistory, timer, stopwatch, alarm,
// water-intake). Clock-like previews tick with the editor's 1 s event; widgets whose state lives
// in the widget-data document show their idle state here (the phone is the live view).
import { registerPreview, esc } from '/editor/render.js';
import { currentLang } from '/editor/i18n.js';

const pad = (n) => String(n).padStart(2, '0');
const DAYS = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];
const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
const mondayIndex = (d) => (d.getDay() + 6) % 7;
const longDate = (d) => `${DAYS[mondayIndex(d)]}, ${d.getDate()} ${MONTHS[d.getMonth()]}`;
const hm = (d, h12) => h12 ? `${(d.getHours() + 11) % 12 + 1}:${pad(d.getMinutes())} ${d.getHours() < 12 ? 'AM' : 'PM'}` : `${pad(d.getHours())}:${pad(d.getMinutes())}`;
const muted = 'style="opacity:.6"';

/** Date in an IANA zone as a "local-looking" Date (fields hold the zone's wall clock), or null. */
export function inZone(zone, now = new Date()) {
  try {
    const p = Object.fromEntries(new Intl.DateTimeFormat('en-GB', { timeZone: zone, year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric', hourCycle: 'h23' })
      .formatToParts(now).map((x) => [x.type, +x.value]));
    return new Date(p.year, p.month - 1, p.day, p.hour, p.minute, p.second);
  } catch { return null; }
}

export function wordTime(hour, minute) {
  const NUM = ['twelve', 'one', 'two', 'three', 'four', 'five', 'six', 'seven', 'eight', 'nine', 'ten', 'eleven'];
  const total = hour * 60 + minute, r = Math.round(total / 5) * 5;
  const lead = r === total ? "it's" : total > r ? "it's just after" : "it's almost";
  const m = ((r % 60) + 60) % 60, hr = Math.floor(r / 60) % 24;
  const mins = { 5: 'five', 10: 'ten', 15: 'quarter', 20: 'twenty', 25: 'twenty-five', 30: 'half' };
  let main;
  if (m === 0) main = hr === 0 ? ['midnight'] : hr === 12 ? ['noon'] : [NUM[hr % 12], "o'clock"];
  else if (m <= 30) main = [mins[m], 'past', NUM[hr % 12]];
  else main = [mins[60 - m], 'to', NUM[(hr + 1) % 12]];
  return { lead, main };
}

registerPreview('clock', (w, c) => {
  const o = w.options || {}, now = new Date(), h24 = o.hour24 !== false;
  const colon = o.blinkColon !== false && now.getSeconds() % 2 ? '<span style="opacity:.25">:</span>' : ':';
  const h = h24 ? pad(now.getHours()) : (now.getHours() + 11) % 12 + 1;
  const sec = o.show_seconds ? `:${pad(now.getSeconds())}` : '';
  const ap = h24 ? '' : `<span class="pv-unit">${now.getHours() < 12 ? 'AM' : 'PM'}</span>`;
  const local = now.toLocaleDateString(document.documentElement.lang, { weekday: 'long', day: 'numeric', month: 'long' });
  const date = o.show_date !== false && o.date !== false ? `<div class="pv-sub">${esc(local)}</div>` : '';
  const st = c.state, parts = [];
  if (st) {
    parts.push(`CPU ${Math.round(st.cpu.total)}%`);
    if (st.ram.total) parts.push(`RAM ${Math.round(st.ram.used / st.ram.total * 100)}%`);
  }
  const quotas = c.feedIds.find(id => id.startsWith('quotas:'));
  for (const p of c.feed(quotas)?.data?.providers || []) {
    const l = p.limits?.find(l => l.window_s === 18000) || p.limits?.[0];
    if (Number.isFinite(l?.percent)) parts.push(`${p.name} ${Math.round(Math.max(0, 100 - l.percent))}%`);
  }
  const status = o.status !== false ? `<div class="pv-sub">${esc(parts.join(' · '))}</div>` : '';
  const align = o.align === 'start' ? 'text-align:left;margin:auto auto auto 0' : '';
  return `<div class="pv-center" style="${align}">${status}<div class="pv-big">${h}${colon}${pad(now.getMinutes())}${sec}${ap}</div>${date}</div>`;
});

registerPreview('analog', (w) => {
  const o = w.options || {};
  const t = o.zone ? inZone(String(o.zone).trim()) || new Date() : new Date();
  const H = t.getHours() % 12, M = t.getMinutes(), S = t.getSeconds();
  let ticks = '';
  for (let i = 0; i < 60; i++) {
    const big = i % 5 === 0, a = i * Math.PI / 30, r0 = big ? 40 : 43.5;
    ticks += `<line x1="${50 + r0 * Math.sin(a)}" y1="${50 - r0 * Math.cos(a)}" x2="${50 + 46.5 * Math.sin(a)}" y2="${50 - 46.5 * Math.cos(a)}" stroke="currentColor" stroke-width="${big ? 1.6 : .6}" opacity="${big ? 1 : .5}"/>`;
  }
  const nums = o.numbers ? [12, 3, 6, 9].map((n, i) => `<text x="${50 + 33 * Math.sin(i * Math.PI / 2)}" y="${50 - 33 * Math.cos(i * Math.PI / 2) + 3.6}" text-anchor="middle" font-size="10" font-weight="700" fill="currentColor">${n}</text>`).join('') : '';
  const hand = (len, w2, ang, col) => `<line x1="50" y1="50" x2="${50 + len * Math.sin(ang)}" y2="${50 - len * Math.cos(ang)}" stroke="${col}" stroke-width="${w2}" stroke-linecap="round"/>`;
  const sec = o.seconds !== false ? hand(40, 1, S * Math.PI / 30, 'var(--pv-accent)') : '';
  return `<div class="pv-center"><svg viewBox="0 0 100 100" style="height:min(${o.label ? 78 : 92}cqh,92cqw);width:min(${o.label ? 78 : 92}cqh,92cqw)"><circle cx="50" cy="50" r="48.5" fill="none" stroke="currentColor" opacity=".25"/>${ticks}${nums}` +
    `${hand(26, 3.2, (H * 30 + M * .5) * Math.PI / 180, 'currentColor')}${hand(38, 2.2, (M * 6 + S * .1) * Math.PI / 180, 'currentColor')}${sec}<circle cx="50" cy="50" r="2.4" fill="var(--pv-accent)"/></svg>` +
    `${o.label ? `<div class="pv-sub">${esc(o.label)}</div>` : ''}</div>`;
});

registerPreview('worldclock', (w) => {
  const lines = Array.isArray(w.options?.zones) && w.options.zones.some((z) => String(z).trim()) ? w.options.zones
    : ['Tallinn=Europe/Tallinn', 'Istanbul=Europe/Istanbul', 'London=Europe/London', 'New York=America/New_York', 'Tokyo=Asia/Tokyo'];
  const now = new Date();
  const cells = lines.map((l) => {
    l = String(l).trim();
    if (!l) return '';
    const i = l.indexOf('=');
    const name = i > 0 ? l.slice(0, i).trim() : l.split('/').pop().replace(/_/g, ' '), zone = i > 0 ? l.slice(i + 1).trim() : l;
    const z = inZone(zone, now);
    if (!z) return `<div style="text-align:center"><div class="pv-label">${esc(name)}</div><div class="pv-big">??</div><div class="pv-sub bad">unknown zone</div></div>`;
    const day = Math.round((new Date(z.getFullYear(), z.getMonth(), z.getDate()) - new Date(now.getFullYear(), now.getMonth(), now.getDate())) / 864e5);
    const diff = Math.round((new Date(z.getFullYear(), z.getMonth(), z.getDate(), z.getHours(), z.getMinutes()) - new Date(now.getFullYear(), now.getMonth(), now.getDate(), now.getHours(), now.getMinutes())) / 60000);
    const word = day > 0 ? 'Tomorrow' : day < 0 ? 'Yesterday' : 'Today';
    const note = diff === 0 ? word : `${word}, ${diff > 0 ? '+' : '-'}${Math.floor(Math.abs(diff) / 60)}h${Math.abs(diff) % 60 ? pad(Math.abs(diff) % 60) : ''}`;
    return `<div style="text-align:center"><div class="pv-label">${esc(name)}</div><div class="pv-big" style="font-size:min(30cqh,9cqw)">${hm(z, false)}</div><div class="pv-sub" ${muted}>${note}</div></div>`;
  }).join('');
  return `<div style="flex:1;display:flex;justify-content:space-around;align-items:center;gap:8px">${cells}</div>`;
});

registerPreview('wordclock', () => {
  const now = new Date(), t = wordTime(now.getHours(), now.getMinutes());
  const words = t.main.map((x, i) => i === t.main.length - 1 ? `<span style="color:var(--pv-accent)">${esc(x)}</span>` : esc(x)).join(' ');
  return `<div style="margin:auto 0"><div class="pv-sub">${t.lead}</div><div class="pv-big" style="white-space:normal;font-size:min(22cqh,9cqw)">${words}</div><div class="pv-sub">${esc(longDate(now))}</div></div>`;
});

registerPreview('calendar', () => {
  const now = new Date(), y = now.getFullYear(), m = now.getMonth();
  const lead = mondayIndex(new Date(y, m, 1)), days = new Date(y, m + 1, 0).getDate();
  const cells = ['M', 'T', 'W', 'T', 'F', 'S', 'S'].map((d, i) => `<span style="opacity:.55${i > 4 ? ';color:var(--pv-accent)' : ''}">${d}</span>`);
  for (let i = 0; i < lead; i++) cells.push('<span></span>');
  for (let d = 1; d <= days; d++) {
    const today = d === now.getDate(), we = (lead + d - 1) % 7 > 4;
    cells.push(`<span style="${today ? 'background:var(--pv-accent);color:var(--pv-bg);border-radius:50%;font-weight:700' : we ? 'color:var(--pv-accent)' : ''}">${d}</span>`);
  }
  return `<div style="flex:1;display:flex;flex-direction:column;min-width:0"><div class="pv-label" style="text-align:center;opacity:1;font-weight:700">${MONTHS[m]} ${y}</div>` +
    `<div style="flex:1;display:grid;grid-template-columns:repeat(7,1fr);text-align:center;align-items:center;font-size:min(8cqh,5cqw)">${cells.join('')}</div></div>`;
});

function eventsOf(ctx) {
  const f = ctx.feed(ctx.feedIds[0]);
  if (!f) return { note: ctx.feedIds.length ? 'loading\u2026' : 'Set a calendar source (ICS file or URL) in the options' };
  if (!f.ok) return { note: f.error || 'calendar unavailable', bad: true };
  return { events: (f.data?.events || []).slice().sort((a, b) => a.start - b.start) };
}
const keep = (w) => { const only = String(w.options?.calendars || '').split(',').map((s) => s.trim().toLowerCase()).filter(Boolean); return (e) => !only.length || only.includes(String(e.calendar).toLowerCase()); };
const note = (n) => `<div class="pv-center pv-sub ${n.bad ? 'bad' : ''}">${esc(n.note)}</div>`;

registerPreview('agenda', (w, ctx) => {
  const r = eventsOf(ctx);
  if (!r.events) return note(r);
  const now = Date.now(), days = Math.min(14, Math.max(1, +w.options?.days || 7));
  const list = r.events.filter((e) => e.end > now && e.start < now + days * 864e5 && keep(w)(e));
  const rows = list.slice(0, 8).map((e) => {
    const d = new Date(e.start);
    const when = e.allDay ? 'all day' : hm(d, false);
    const loc = w.options?.location !== false && e.location ? ` <small ${muted}>\u00b7 ${esc(e.location)}</small>` : '';
    return `<div style="display:flex;gap:6px;align-items:center;font-size:min(8cqh,5cqw);white-space:nowrap;overflow:hidden"><i style="width:7px;height:7px;border-radius:50%;background:${esc(e.color || 'var(--pv-accent)')}"></i><span ${muted}>${when}</span><span style="overflow:hidden;text-overflow:ellipsis">${esc(e.title)}${loc}</span></div>`;
  }).join('');
  return `<div style="flex:1;min-width:0"><div class="pv-label">${esc(w.options?.title || 'Agenda')}</div>${rows || `<div class="pv-sub">Nothing in the next ${days} days</div>`}</div>`;
});

registerPreview('nextup', (w, ctx) => {
  const r = eventsOf(ctx);
  if (!r.events) return note(r);
  const now = Date.now();
  const list = r.events.filter((e) => !e.allDay && e.end > now && keep(w)(e));
  const cur = list.find((e) => e.start <= now), ev = cur || list.find((e) => e.start > now);
  if (!ev) return `<div style="margin:auto 0"><div class="pv-label">${esc(w.options?.title || 'Next up')}</div><div class="pv-big" style="font-size:min(18cqh,8cqw)">No events</div></div>`;
  const mins = Math.max(1, Math.round(((cur ? ev.end : ev.start) - now) / 60000));
  const dur = mins < 60 ? `${mins} min` : `${Math.floor(mins / 60)}h ${pad(mins % 60)}m`;
  const bar = cur ? `<div class="pv-bar"><i style="width:${Math.min(100, (now - ev.start) / (ev.end - ev.start) * 100)}%"></i></div>` : '';
  return `<div style="flex:1;min-width:0;border-left:3px solid ${esc(ev.color || 'var(--pv-accent)')};padding-left:8px;display:flex;flex-direction:column;justify-content:center"><div class="pv-label">${esc(w.options?.title || 'Next up')}</div>` +
    `<div class="pv-big" style="font-size:min(20cqh,9cqw);color:${esc(ev.color || 'var(--pv-accent)')}">${cur ? dur + ' left' : 'in ' + dur}</div><div style="font-weight:700;font-size:min(13cqh,6cqw)">${esc(ev.title)}</div>` +
    `<div class="pv-sub">${hm(new Date(ev.start), false)}\u2013${hm(new Date(ev.end), false)}${ev.location ? ' \u00b7 ' + esc(ev.location) : ''}</div>${bar}</div>`;
});

registerPreview('progress', () => {
  const now = new Date(), y = now.getFullYear();
  const day0 = new Date(y, now.getMonth(), now.getDate()), day1 = new Date(y, now.getMonth(), now.getDate() + 1);
  const wk0 = new Date(day0); wk0.setDate(day0.getDate() - mondayIndex(day0));
  const wk1 = new Date(wk0); wk1.setDate(wk0.getDate() + 7);
  const m0 = new Date(y, now.getMonth(), 1), m1 = new Date(y, now.getMonth() + 1, 1), y0 = new Date(y, 0, 1), y1 = new Date(y + 1, 0, 1);
  const vals = [[day0, day1], [wk0, wk1], [m0, m1], [y0, y1]].map(([a, b]) => (now - a) / (b - a));
  const rows = ['Day', 'Week', 'Month', 'Year'].map((n, i) => `<div style="font-size:min(11cqh,5cqw)"><div style="display:flex;justify-content:space-between"><span ${muted}>${n}</span><b>${(vals[i] * 100).toFixed(i === 3 ? 1 : 0)}%</b></div><div class="pv-bar" style="height:.5em"><i style="width:${vals[i] * 100}%"></i></div></div>`).join('');
  return `<div style="flex:1;display:flex;flex-direction:column;gap:3cqh;justify-content:center"><div class="pv-label">Time</div>${rows}</div>`;
});

function fmtCountdown(diff) {
  const past = diff < 0, d = Math.abs(diff);
  const days = Math.floor(d / 864e5), hrs = Math.floor(d % 864e5 / 36e5), mins = Math.floor(d % 36e5 / 6e4), secs = Math.floor(d % 6e4 / 1e3);
  return (past ? '+' : '') + (days ? `${days}d ${hrs}h` : hrs ? `${hrs}h ${pad(mins)}m` : `${mins}:${pad(secs)}`);
}
registerPreview('countdown', (w) => {
  const o = w.options || {};
  const m = String(o.target ?? '2027-01-01 00:00').trim().match(/^(\d{4})-(\d{2})-(\d{2})(?:[ T](\d{1,2}):(\d{2}))?$/);
  const t = m ? new Date(+m[1], +m[2] - 1, +m[3], +(m[4] || 0), +(m[5] || 0)) : null;
  return `<div style="margin:auto 0"><div class="pv-label">${esc(o.label ?? 'Countdown')}</div><div class="pv-big">${t ? fmtCountdown(t - Date.now()) : '\u2014'}</div>` +
    `<div class="pv-sub">${t ? esc(t.toLocaleString()) : 'Use YYYY-MM-DD HH:MM'}</div></div>`;
});

const ring = (frac, text, sub, color = 'var(--pv-accent)') => {
  const r = 40, c = 2 * Math.PI * r;
  return `<svg viewBox="0 0 100 100" style="height:min(70cqh,60cqw);width:min(70cqh,60cqw)"><circle cx="50" cy="50" r="${r}" class="pv-track"/><circle cx="50" cy="50" r="${r}" class="pv-arc" style="stroke:${color}" stroke-dasharray="${(c * frac).toFixed(1)} ${c.toFixed(1)}" transform="rotate(-90 50 50)"/>` +
    `<text x="50" y="${sub ? 50 : 56}" class="pv-gtext" style="font-size:19px">${text}</text>${sub ? `<text x="50" y="66" class="pv-glabel">${sub}</text>` : ''}</svg>`;
};
registerPreview('pomodoro', (w) => {
  const o = w.options || {}, f = Math.max(1, +o.focus || 25);
  return `<div class="pv-center">${ring(0, `${f}:00`, 'Focus')}<div class="pv-sub">\u25b6 starts on the phone</div></div>`;
});
registerPreview('timer', (w) => {
  const o = w.options || {};
  const presets = (Array.isArray(o.presets) && o.presets.length ? o.presets : ['1', '3', '5', '10', '15', '25']).slice(0, 8);
  const col = o.color || '#38bdf8';
  const chips = presets.map((p) => `<span style="padding:.35em .9em;border-radius:99px;background:color-mix(in srgb,var(--pv-fg) 14%,transparent);font-weight:700;font-size:min(10cqh,6cqw)">${esc(p)}m</span>`).join('');
  return `<div style="flex:1"><div class="pv-label" style="color:${esc(col)}">${esc(o.label || 'Timer')}</div><div style="display:flex;flex-wrap:wrap;gap:6px;margin-top:6px;justify-content:center">${chips}</div></div>`;
});
registerPreview('stopwatch', () => '<div class="pv-center"><div class="pv-label">Stopwatch</div><div class="pv-big">0:00.00</div><div class="pv-sub">\u25b6 start \u00b7 lap \u00b7 reset on the phone</div></div>');
registerPreview('alarm', (w) => `<div class="pv-center"><div class="pv-label">${esc(w.options?.title || 'Next alarm')}</div><div class="pv-big">\u2014</div><div class="pv-sub">alarms are added on the phone (+)</div></div>`);
registerPreview('water-intake', (w) => {
  const goal = Math.max(1, +w.options?.goalMl || 2000);
  return `<div style="flex:1;display:flex;flex-direction:column;justify-content:center;gap:4px"><div class="pv-label">Water intake</div><div class="pv-big" style="font-size:min(18cqh,8cqw)">0 / ${goal} ml</div><div class="pv-bar"><i style="width:0;background:#38bdf8"></i></div><div class="pv-sub">${goal} ml remaining \u00b7 +250 \u00b7 +500</div></div>`;
});

registerPreview('focushistory', (_w, ctx) => {
  const f = ctx.feed('focus');
  const days = f?.ok ? f.data?.days || {} : {};
  const out = [];
  for (let i = 6; i >= 0; i--) { const d = new Date(); d.setDate(d.getDate() - i); out.push([DAYS[mondayIndex(d)].slice(0, 3), days[`${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`] || 0]); }
  const max = Math.max(1, ...out.map((x) => x[1])), total = out.reduce((a, x) => a + x[1], 0);
  const pts = out.map((x, i) => `${(i + .5) / 7 * 100},${37 - x[1] / max * 34}`).join(' ');
  return `<div style="flex:1;display:flex;flex-direction:column;min-width:0"><div class="pv-label" style="display:flex;justify-content:space-between"><span>Focus history</span><b>${total} min</b></div>` +
    `<svg viewBox="0 0 100 40" preserveAspectRatio="none" style="flex:1;min-height:0"><polyline points="${pts}" fill="none" stroke="var(--pv-accent)" stroke-width="2" vector-effect="non-scaling-stroke"/></svg>` +
    `<div style="display:flex;justify-content:space-around;font-size:min(9cqh,5cqw)" ${muted}>${out.map((x) => `<span>${x[0]}</span>`).join('')}</div></div>`;
});

// ---- prayer times: same equations as the phone (USNO / PrayTimes style)
const D2R = Math.PI / 180;
const sinD = (d) => Math.sin(d * D2R), cosD = (d) => Math.cos(d * D2R), tanD = (d) => Math.tan(d * D2R);
const fixA = (a) => a - 360 * Math.floor(a / 360), fixH = (h) => h - 24 * Math.floor(h / 24);
const METHODS = { mwl: [18, 17], isna: [15, 15], egypt: [19.5, 17.5], makkah: [18.5, null], diyanet: [18, 17], karachi: [18, 18] };
function julian(y, m, d) { if (m <= 2) { y -= 1; m += 12; } const a = Math.floor(y / 100), b = 2 - a + Math.floor(a / 4); return Math.floor(365.25 * (y + 4716)) + Math.floor(30.6001 * (m + 1)) + d + b - 1524.5; }
function sun(jd) { const d = jd - 2451545, g = fixA(357.529 + .98560028 * d), q = fixA(280.459 + .98564736 * d), l = fixA(q + 1.915 * sinD(g) + .02 * sinD(2 * g)), e = 23.439 - 3.6e-7 * d; const ra = Math.atan2(cosD(e) * sinD(l), cosD(l)) / D2R / 15; return { decl: Math.asin(sinD(e) * sinD(l)) / D2R, eqt: q / 15 - fixH(ra) }; }
export function prayerTimes(date, lat, lon, o = {}) {
  const [fa, ia] = METHODS[o.method] || METHODS.mwl, hanafi = o.asr === 'hanafi';
  const jd = julian(date.getFullYear(), date.getMonth() + 1, date.getDate()) - lon / 360;
  const mid = (t) => fixH(12 - sun(jd + t).eqt);
  const at = (ang, t, ccw) => { const decl = sun(jd + t).decl, cosH = (-sinD(ang) - sinD(decl) * sinD(lat)) / (cosD(decl) * cosD(lat)); if (cosH < -1 || cosH > 1) return NaN; const dt = Math.acos(cosH) / D2R / 15; return mid(t) + (ccw ? -dt : dt); };
  const pass = (t) => { const decl = sun(jd + t.asr).decl; const asrAng = -Math.atan(1 / ((hanafi ? 2 : 1) + tanD(Math.abs(lat - decl)))) / D2R; const sunset = at(.833, t.sunset, false); return { fajr: at(fa, t.fajr, true), sunrise: at(.833, t.sunrise, true), dhuhr: mid(t.dhuhr), asr: at(asrAng, t.asr, false), sunset, isha: ia == null ? sunset + 1.5 : at(ia, t.isha, false) }; };
  let t = pass({ fajr: 5 / 24, sunrise: 6 / 24, dhuhr: .5, asr: 13 / 24, sunset: 18 / 24, isha: 18 / 24 });
  const f = (x, d) => Number.isFinite(x) ? x / 24 : d;
  t = pass({ fajr: f(t.fajr, 5 / 24), sunrise: f(t.sunrise, 6 / 24), dhuhr: f(t.dhuhr, .5), asr: f(t.asr, 13 / 24), sunset: f(t.sunset, 18 / 24), isha: f(t.isha, 18 / 24) });
  const off = -date.getTimezoneOffset() / 60 - lon / 15;
  const plus = (k) => (o.adjust && Number(o[k]) || 0) / 60;
  const out = { fajr: t.fajr + plus('adjFajr'), sunrise: t.sunrise, dhuhr: t.dhuhr + plus('adjDhuhr'), asr: t.asr + plus('adjAsr'), maghrib: t.sunset + plus('adjMaghrib'), isha: t.isha + plus('adjIsha') };
  for (const k of Object.keys(out)) out[k] = fixH(Math.round((out[k] + off) * 60) / 60);
  return out; // hours of the local day
}
const PRAYER = { fajr: ['Fajr', 'Фаджр'], sunrise: ['Sunrise', 'Восход'], dhuhr: ['Dhuhr', 'Зухр'], asr: ['Asr', 'Аср'], maghrib: ['Maghrib', 'Магриб'], isha: ['Isha', 'Иша'] };
registerPreview('prayer-times', (w, ctx) => {
  const o = w.options || {}, ru = currentLang() === 'ru';
  let lat = parseFloat(o.lat), lon = parseFloat(o.lon);
  if (!(Number.isFinite(lat) && Number.isFinite(lon))) {
    const place = /@(-?[\d.]+),(-?[\d.]+)$/.exec(o.location || ''), d = ctx.feed(ctx.feedIds[0])?.data;
    if (place) { lat = Number(place[1]); lon = Number(place[2]); }
    else if (d && Number.isFinite(d.lat)) { lat = d.lat; lon = d.lon; }
    else return `<div class="pv-center pv-sub">${ru ? 'Выберите город в настройках виджета' : 'Choose a location in the options'}</div>`;
  }
  const t = prayerTimes(new Date(), lat, lon, o), five = ['fajr', 'dhuhr', 'asr', 'maghrib', 'isha'];
  const hm = (x) => (Number.isFinite(x) ? `${pad(Math.floor(x))}:${pad(Math.round((x % 1) * 60) % 60)}` : '--:--');
  const d = new Date(), now = d.getHours() + d.getMinutes() / 60;
  const next = five.find((k) => t[k] > now) ?? 'fajr', last = [...five].reverse().find((k) => t[k] <= now) ?? 'isha';
  const mins = Math.max(0, Math.round(fixH(t[next] - now) * 60));
  const keys = o.sunrise ? ['fajr', 'sunrise', 'dhuhr', 'asr', 'maghrib', 'isha'] : five;
  const name = (k) => PRAYER[k][ru ? 1 : 0];
  const list = `<div style="flex:1;min-width:0;display:flex;flex-direction:column;justify-content:center">${keys.map((k) =>
    `<div style="display:flex;justify-content:space-between;gap:.5em;font-size:min(${o.sunrise ? 11 : 13}cqh,6cqw);${k === next ? 'color:#fac750;font-weight:700' : t[k] <= now || k === 'sunrise' ? 'opacity:.6' : ''}"><span>${name(k)}</span><span>${hm(t[k])}</span></div>`).join('')}</div>`;
  if (o.style === 'list') return list;
  // the day as a ring: noon at the top
  const at = (h, r = 40) => { const a = (h / 24 - .75) * 2 * Math.PI; return [50 + r * Math.cos(a), 50 + r * Math.sin(a)].map((v) => v.toFixed(2)); };
  const arc = (from, to, col) => `<path d="M${at(from)}A40 40 0 ${fixH(to - from) > 12 ? 1 : 0} 1 ${at(to)}" fill="none" stroke="${col}" stroke-width="7.5" stroke-linecap="round"/>`;
  const dot = (h, r, col) => { const [x, y] = at(h); return `<circle cx="${x}" cy="${y}" r="${r}" fill="${col}"/>`; };
  const ring = `<svg viewBox="0 0 100 100" style="height:100%;max-width:100%;flex:none;aspect-ratio:1"><circle cx="50" cy="50" r="40" fill="none" stroke="#ffffff1c" stroke-width="7.5"/>${arc(t[last], t[next], '#1f5f58')}${arc(t[last], now, '#2dd4bf')}` +
    five.map((k) => dot(t[k], k === next ? 5.5 : 3.2, k === next ? '#fac750' : '#2dd4bf')).join('') + dot(now, 3, '#fff') +
    `<text x="50" y="39" text-anchor="middle" font-size="12.5" font-weight="700" fill="#fac750">${name(next)}</text><text x="50" y="59" text-anchor="middle" font-size="22" font-weight="700" fill="currentColor">${Math.floor(mins / 60)}:${pad(mins % 60)}</text>` +
    `<text x="50" y="72" text-anchor="middle" font-size="9.5" fill="currentColor" opacity=".6">${ru ? 'в' : 'at'} ${hm(t[next])}</text></svg>`;
  return `<div style="flex:1;display:flex;align-items:center;justify-content:center;gap:4cqw;min-width:0;height:100%">${ring}${w.w >= w.h * 1.4 ? list : ''}</div>`;
});
