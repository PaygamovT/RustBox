// Previews of the weather & sky and personal widgets (group "weather and personal").
import { registerPreview } from '/editor/render.js';
import { currentLang } from '/editor/i18n.js';

const wmo = (code, day = 1) => {
  const t = { 0: ['Clear', '☀️', '🌙'], 1: ['Mostly clear', '🌤️', '🌙'], 2: ['Partly cloudy', '⛅', '☁️'], 3: ['Overcast', '☁️'], 45: ['Fog', '🌫️'], 48: ['Rime fog', '🌫️'],
    51: ['Light drizzle', '🌦️'], 53: ['Drizzle', '🌦️'], 55: ['Heavy drizzle', '🌧️'], 56: ['Freezing drizzle', '🌧️'], 57: ['Freezing drizzle', '🌧️'],
    61: ['Light rain', '🌦️'], 63: ['Rain', '🌧️'], 65: ['Heavy rain', '🌧️'], 66: ['Freezing rain', '🌧️'], 67: ['Freezing rain', '🌧️'],
    71: ['Light snow', '🌨️'], 73: ['Snow', '🌨️'], 75: ['Heavy snow', '❄️'], 77: ['Snow grains', '🌨️'], 80: ['Light showers', '🌦️'], 81: ['Showers', '🌧️'],
    82: ['Heavy showers', '⛈️'], 85: ['Snow showers', '🌨️'], 86: ['Heavy snow showers', '❄️'], 95: ['Thunderstorm', '⛈️'], 96: ['Thunderstorm with hail', '⛈️'], 99: ['Severe hail', '⛈️'] }[code];
  const ru = currentLang() === 'ru' && WMO_RU[code];
  return t ? { text: ru || t[0], icon: day === 0 && t[2] ? t[2] : t[1] } : { text: '-', icon: '🌡️' };
};
const WMO_RU = { 0: 'Ясно', 1: 'Почти ясно', 2: 'Переменная облачность', 3: 'Пасмурно', 45: 'Туман', 48: 'Туман с изморозью', 51: 'Лёгкая морось', 53: 'Морось', 55: 'Сильная морось', 56: 'Ледяная морось', 57: 'Ледяная морось',
  61: 'Небольшой дождь', 63: 'Дождь', 65: 'Сильный дождь', 66: 'Ледяной дождь', 67: 'Ледяной дождь', 71: 'Небольшой снег', 73: 'Снег', 75: 'Сильный снег', 77: 'Снежная крупа', 80: 'Небольшой ливень', 81: 'Ливень', 82: 'Сильный ливень',
  85: 'Снегопад', 86: 'Сильный снегопад', 95: 'Гроза', 96: 'Гроза с градом', 99: 'Сильный град' };
const deg = (c, w) => Math.round(w.options.unit === 'fahrenheit' ? c * 9 / 5 + 32 : c);
const msg = (text, bad) => `<div class="pv-center pv-sub${bad ? ' bad' : ''}">${text}</div>`;

/** The widget's first feed `data`, or `{ html }` with the message to show instead. */
function feedData(w, ctx) {
  if (!ctx.feedIds.length) return { html: msg('Set a location in the options') };
  const f = ctx.feed(ctx.feedIds[0]);
  if (!f) return { html: msg('Loading...') };
  if (!f.ok) return { html: msg(ctx.esc(f.error || 'Weather unavailable'), true) };
  return { data: f.data };
}

registerPreview('weather', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx); if (!d) return html;
  const c = d.current, day = d.daily || {};
  const x = wmo(c.weather_code, c.is_day);
  const ru = currentLang() === 'ru';
  const range = day.temperature_2m_max ? `${ru ? 'Макс' : 'High'} ${deg(day.temperature_2m_max[0], w)}° ${ru ? 'мин' : 'Low'} ${deg(day.temperature_2m_min[0], w)}° · ` : '';
  const wet = w.options.humidity && c.relative_humidity_2m != null ? ` · ${ru ? 'влажность ' : ''}${Math.round(c.relative_humidity_2m)}%${ru ? '' : ' humidity'}` : '';
  return `<div style="display:flex;align-items:center;gap:4cqw;margin:auto;max-width:100%"><div style="font-size:min(46cqh,22cqw)">${x.icon}</div>
    <div style="min-width:0"><div class="pv-big">${deg(c.temperature_2m, w)}°</div>
    <div class="pv-sub">${ctx.esc(x.text)} · ${ctx.esc(d.city || '')}</div>
    <div class="pv-sub">${range}${ru ? 'Ощущается как' : 'Feels like'} ${deg(c.apparent_temperature, w)}°${wet}</div></div></div>`;
});

registerPreview('forecast', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx); if (!d) return html;
  const daily = w.options.mode === 'daily';
  let cells = [];
  if (daily) {
    const t = d.daily;
    cells = t.time.map((day, i) => ({ l: i === 0 ? 'Today' : new Date(day + 'T12:00').toLocaleDateString([], { weekday: 'short' }), ic: wmo(t.weather_code[i]).icon,
      v: `${deg(t.temperature_2m_max[i], w)}°`, lo: `${deg(t.temperature_2m_min[i], w)}°`, r: t.precipitation_probability_max?.[i] }));
  } else {
    const h = d.hourly;
    cells = h.time.filter((_, i) => i % 2 === 0).slice(0, 7).map((tm, k) => { const i = k * 2; return { l: k === 0 ? 'Now' : tm.slice(11, 13), ic: wmo(h.weather_code[i], h.is_day[i]).icon, v: `${deg(h.temperature_2m[i], w)}°`, r: h.precipitation_probability?.[i] }; });
  }
  const body = cells.map((c) => `<div style="text-align:center;flex:1;min-width:0;font-size:min(9cqh,5cqw)"><div class="pv-sub">${ctx.esc(c.l)}</div>
    <div style="font-size:1.8em">${c.ic}</div><b>${c.v}</b>${c.lo ? `<div class="pv-sub">${c.lo}</div>` : ''}${c.r >= 20 ? `<div style="color:#60a5fa;font-size:.8em">${c.r}%</div>` : ''}</div>`).join('');
  return `<div style="flex:1;display:flex;flex-direction:column"><div class="pv-label" style="display:flex;justify-content:space-between"><span>${daily ? '7-day forecast' : 'Next hours'}</span><span>${ctx.esc(d.city || '')}</span></div>
    <div style="display:flex;flex:1;align-items:center">${body}</div></div>`;
});

const moon = (ms = Date.now()) => {
  const syn = 29.530588853, age = ((((ms - Date.UTC(2000, 0, 6, 18, 14)) / 864e5) % syn) + syn) % syn;
  const names = ['New moon', 'Waxing crescent', 'First quarter', 'Waxing gibbous', 'Full moon', 'Waning gibbous', 'Last quarter', 'Waning crescent'];
  return { age, syn, illum: (1 - Math.cos(2 * Math.PI * age / syn)) / 2, name: names[Math.floor(((age + syn / 16) % syn) / (syn / 8))] };
};
const moonSvg = (m, size) => {
  const r = 44, rx = Math.abs(Math.cos(2 * Math.PI * m.age / m.syn)) * r, waxing = m.age < m.syn / 2, gib = m.illum > 0.5;
  const d = waxing ? `M50 ${50 - r} A${r} ${r} 0 0 1 50 ${50 + r} A${rx.toFixed(2)} ${r} 0 0 ${gib ? 1 : 0} 50 ${50 - r}Z`
    : `M50 ${50 - r} A${r} ${r} 0 0 0 50 ${50 + r} A${rx.toFixed(2)} ${r} 0 0 ${gib ? 0 : 1} 50 ${50 - r}Z`;
  return `<svg viewBox="0 0 100 100" style="height:${size};width:${size}"><circle cx="50" cy="50" r="44" fill="#ffffff22"/><path d="${d}" fill="#ece9d8"/></svg>`;
};

registerPreview('moon', (w, ctx) => {
  const m = moon();
  const toFull = (((m.syn / 2 - m.age) % m.syn) + m.syn) % m.syn, toNew = (((m.syn - m.age) % m.syn) + m.syn) % m.syn;
  const next = m.age < m.syn / 2 ? `Full moon in ${Math.round(toFull)} days` : `New moon in ${Math.round(toNew)} days`;
  return `<div style="display:flex;align-items:center;gap:4cqw;margin:auto">${moonSvg(m, 'min(60cqh,30cqw)')}<div><b style="font-size:min(14cqh,7cqw)">${m.name}</b>
    <div class="pv-sub">${Math.round(m.illum * 100)}% lit</div><div class="pv-sub">${next}</div></div></div>`;
});

registerPreview('sun', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx); if (!d) return html;
  const day = d.daily, rise = new Date(day.sunrise[0]), set = new Date(day.sunset[0]);
  const hm = (t) => t.toTimeString().slice(0, 5);
  const m = moon();
  const mins = Math.round((set - rise) / 60000);
  return `<div style="flex:1;display:flex;flex-direction:column;justify-content:space-between"><div class="pv-label">Sun &amp; moon <span style="float:right">Day ${Math.floor(mins / 60)}h ${String(mins % 60).padStart(2, '0')}m${day.uv_index_max ? ' · UV ' + Math.round(day.uv_index_max[0]) : ''}</span></div>
    <svg viewBox="0 0 200 80" style="width:100%;flex:1;min-height:0"><path d="M10 75 A90 70 0 0 1 190 75" fill="none" stroke="#ffffff22" stroke-width="3"/><line x1="2" y1="75" x2="198" y2="75" stroke="#ffffff44"/></svg>
    <div style="display:flex;justify-content:space-between;font-size:min(9cqh,5cqw)"><span>↑ ${hm(rise)}</span><b>${ctx.esc(d.city || '')}</b><span>${hm(set)} ↓</span></div>
    <div class="pv-sub">${m.name} · ${Math.round(m.illum * 100)}%</div></div>`;
});

const AQI = [[20, 'Good', '#22c55e'], [40, 'Fair', '#84cc16'], [60, 'Moderate', '#eab308'], [80, 'Poor', '#f97316'], [100, 'Very poor', '#ef4444'], [1e9, 'Extremely poor', '#a855f7']];
registerPreview('air', (w, ctx) => {
  const { data: d, html } = feedData(w, ctx); if (!d) return html;
  const band = Number.isFinite(d.aqi) ? AQI.find((b) => d.aqi <= b[0]) : null;
  const chips = [['PM2.5', d.pm2_5], ['PM10', d.pm10], ['O₃', d.ozone], ['NO₂', d.no2]].filter((x) => x[1] != null).map(([n, v]) => `<span style="background:#ffffff1a;border-radius:99px;padding:0 .6em">${n} ${Math.round(v)}</span>`).join(' ');
  return `<div style="flex:1;display:flex;flex-direction:column;justify-content:space-between"><div class="pv-label">Air quality <span style="float:right">${ctx.esc(d.city || '')}</span></div>
    <div style="display:flex;align-items:baseline;gap:3cqw"><span class="pv-big" style="color:${band ? band[2] : 'inherit'}">${band ? Math.round(d.aqi) : '—'}</span><span class="pv-sub">${band ? band[1] + ' · European AQI' : 'Unavailable'}</span></div>
    <div style="font-size:min(8cqh,4.5cqw)">${chips}</div></div>`;
});

registerPreview('note', (w, ctx) => {
  const text = String(w.options.text ?? 'Write something here…');
  const size = text.length < 25 ? 15 : text.length < 70 ? 10.5 : text.length < 160 ? 8 : 6.5;
  return `<div style="flex:1;margin:-3cqmin;padding:4cqmin;background:${ctx.esc(w.options.color || '#fbbf24')};color:#17181c;font-size:${size}cqmin;line-height:1.2;white-space:pre-wrap;overflow:hidden">${ctx.esc(text)}</div>`;
});

registerPreview('checklist', (w, ctx) => {
  const items = Array.isArray(w.options.items) ? w.options.items : ['Water the plants', 'Stretch', 'Inbox zero'];
  const rows = items.map((t) => `<div style="display:flex;gap:2cqw;align-items:center"><i style="width:1.1em;height:1.1em;border-radius:4px;background:#ffffff26;flex:none"></i><span style="min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${ctx.esc(t)}</span></div>`).join('');
  return `<div style="flex:1;display:flex;flex-direction:column;gap:1.5cqh;font-size:min(8cqh,5cqw);overflow:hidden"><div class="pv-label" style="display:flex;justify-content:space-between"><span>${ctx.esc(w.options.title || 'Today')}</span><span>0 / ${items.length}</span></div>${rows}</div>`;
});

registerPreview('counter', (w, ctx) => `<div style="flex:1;display:flex;flex-direction:column;justify-content:space-between;align-items:center"><div class="pv-label">${ctx.esc(w.options.label || 'Counter')}</div>
  <div class="pv-big" style="color:${ctx.esc(w.options.color || '#a78bfa')}">0</div><div style="display:flex;gap:2cqw;width:100%"><span style="flex:1;text-align:center;background:#ffffff1f;border-radius:8px">−</span><span style="flex:1;text-align:center;background:${ctx.esc(w.options.color || '#a78bfa')};color:#111;border-radius:8px">+</span></div></div>`);

registerPreview('breathe', (w) => `<div class="pv-center"><div style="width:min(70cqh,60cqw);height:min(70cqh,60cqw);border-radius:50%;background:#ffffff1a;display:grid;place-items:center"><div style="width:45%;height:45%;border-radius:50%;background:var(--pv-accent);opacity:.6"></div></div><div class="pv-sub">Tap to start · ${{ box: '4-4-4-4', relax: '4-7-8', calm: '5-5' }[w.options.pattern] || '4-4-4-4'}</div></div>`);

const QUOTES = [['The best way out is always through.', 'Robert Frost'], ['Simplicity is the ultimate sophistication.', 'Leonardo da Vinci'], ['Done is better than perfect.', 'Sheryl Sandberg']];
registerPreview('quote', (w, ctx) => {
  const custom = (Array.isArray(w.options.quotes) ? w.options.quotes : []).filter(Boolean).map((l) => { const i = l.lastIndexOf(' — '); return i > 0 ? [l.slice(0, i), l.slice(i + 3)] : [l, '']; });
  const [q, a] = (custom.length ? custom : QUOTES)[0];
  return `<div style="margin:auto;font-size:min(14cqh,6cqw)"><div>“${ctx.esc(q)}”</div>${a ? `<div class="pv-sub" style="text-align:right">— ${ctx.esc(a)}</div>` : ''}</div>`;
});

registerPreview('label', (w, ctx) => `<div style="margin:auto 0;font-size:min(60cqh,12cqw);font-weight:700;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${ctx.esc(w.options.text || '')}</div>`);

registerPreview('battery', () => `<div class="pv-center"><div class="pv-big">76<span class="pv-unit">%</span></div><div class="pv-label">Phone</div><div class="pv-sub">The panel phone reports its own battery</div></div>`);

registerPreview('pet', (w) => `<div class="pv-center"><div style="font-size:min(60cqh,30cqw);filter:drop-shadow(0 0 0 ${w.options.color || '#4ade80'})">🟢</div><div class="pv-sub">Just hanging out</div></div>`);

registerPreview('phoneapps', (w, ctx) => `<div class="pv-center"><div class="pv-label">${ctx.esc(w.options.title || 'Apps')}</div><div class="pv-sub">The apps of the panel phone, listed on the phone itself</div></div>`);

registerPreview('pcswitch', (w, ctx) => `<div class="pv-center"><div class="pv-label">${ctx.esc(w.options.title ?? 'Computers')}</div><div class="pv-sub">Switch between the computers this phone is paired with</div></div>`);

registerPreview('photos', (w, ctx) => {
  if (!ctx.feedIds.length) return msg('Set a PC folder or an Immich album');
  const f = ctx.feed(ctx.feedIds[0]);
  if (!f) return msg('Loading...');
  if (!f.ok) return msg(ctx.esc(f.error || 'Photos unavailable'), true);
  return `<div style="position:relative;flex:1;margin:-3cqmin;background:#000 url(data:image/jpeg;base64,${f.data.jpeg}) center/${w.options.fit === 'contain' ? 'contain' : 'cover'} no-repeat">${w.options.filename ? `<div style="position:absolute;left:0;right:0;bottom:0;padding:.3em .6em;background:#0008;font-size:min(8cqh,4cqw)">${ctx.esc(f.data.name)}</div>` : ''}</div>`;
});
