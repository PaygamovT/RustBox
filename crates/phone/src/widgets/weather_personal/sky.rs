//! Weather & sky widgets: `weather`, `forecast`, `sun`, `air`, `moon`.

use chrono::{Datelike, Duration as ChronoDuration, NaiveDate, NaiveDateTime};
use macroquad::prelude::{Color, Vec2};
use serde_json::Value;

use super::astro;
use super::detail;
use super::icons;
use super::util::title_row;
use crate::core::i18n::is_ru;
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, color, line, polyline, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("weather", || Box::new(Weather));
    reg.register("forecast", || Box::new(Forecast));
    reg.register("sun", || Box::new(SunMoon));
    reg.register("air", || Box::new(Air));
    reg.register("moon", || Box::new(Moon));
}

/// `Ok(data)` of the widget's feed, or the text to show instead ("Loading...", the agent's error).
fn feed_or_message<'a>(w: &'a WidgetView) -> Result<&'a Value, String> {
    if w.feed_ids().is_empty() {
        return Err("Set a location in the widget options".into());
    }
    match w.first_feed() {
        None => Err("Loading...".into()),
        Some(f) if f.ok => Ok(&f.data),
        Some(f) => Err(f.error.clone().unwrap_or_else(|| "Weather unavailable".into())),
    }
}

fn message(cx: &DrawCtx, r: Rect, text: &str) {
    crate::ui::empty::draw(cx, r, text);
}

fn fahrenheit(w: &WidgetView) -> bool {
    w.opt_str("unit") == Some("fahrenheit")
}

/// Degrees in the chosen unit (the feed is always Celsius).
pub fn deg(c: f64, f: bool) -> i64 {
    (if f { c * 9.0 / 5.0 + 32.0 } else { c }).round() as i64
}

/// A tap opens the full-screen page.
fn open_detail(cx: &mut TapCtx, rect: Rect) -> Option<Action> {
    if !detail::open(cx.view, rect) {
        cx.toast(if is_ru() { "Погода ещё не загружена" } else { "No weather yet" });
    }
    None
}

struct Weather;

impl WidgetImpl for Weather {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let d = match feed_or_message(w) {
            Ok(d) => d,
            Err(m) => return message(cx, r, &m),
        };
        let c = &d["current"];
        let f = fahrenheit(w);
        let code = c["weather_code"].as_i64().unwrap_or(-1);
        let night = c["is_day"].as_i64() == Some(0);
        let ru = is_ru();
        let city = d["city"].as_str().unwrap_or("");
        let temp = format!("{}°", deg(c["temperature_2m"].as_f64().unwrap_or(0.0), f));
        let day = &d["daily"];
        let range = match (day["temperature_2m_max"][0].as_f64(), day["temperature_2m_min"][0].as_f64()) {
            (Some(hi), Some(lo)) => Some((deg(hi, f), deg(lo, f))),
            _ => None,
        };
        let kind = icons::classify(code);
        let small_tile = r.w < 170.0;
        let compact = r.h < 52.0;
        if small_tile && !compact {
            // icon and temperature on top (or above each other in a tall tile), short lines below
            let tall = r.h > r.w * 1.15;
            let top = if tall { r.h * 0.6 } else { r.h * 0.46 };
            if tall {
                let icon = (top * 0.6).min(r.w * 0.8);
                icons::draw(kind, night, r.x + r.w / 2.0, r.y + icon * 0.5, icon);
                cx.fonts.draw_fit(&temp, r.x + r.w / 2.0, r.y + top, (top * 0.36).min(48.0), r.w, 0.5, Weight::Bold, cx.fg());
            } else {
                icons::draw(kind, night, r.x + top * 0.5, r.y + top * 0.5, top);
                cx.fonts.draw_fit(&temp, r.right(), r.y + top * 0.82, top * 0.88, r.w - top - 6.0, 1.0, Weight::Bold, cx.fg());
            }
            let mut lines = vec![(icons::describe(code).to_string(), cx.fg())];
            if let Some((hi, lo)) = range {
                lines.push((format!("{hi}° / {lo}°"), cx.muted()));
            }
            lines.push((city.to_string(), cx.muted()));
            let step = ((r.bottom() - r.y - top) / lines.len() as f32).min(20.0);
            for (i, (text, col)) in lines.iter().enumerate() {
                let (x, anchor) = if tall { (r.x + r.w / 2.0, 0.5) } else { (r.x, 0.0) };
                cx.fonts.draw_fit(text, x, r.y + top + step * (i as f32 + 0.86), step * 0.86, r.w, anchor, Weight::Regular, *col);
            }
            return;
        }
        let icon = (r.h.min(r.w * 0.38) * 0.95).max(24.0);
        icons::draw(kind, night, r.x + icon / 2.0, r.y + r.h / 2.0, icon);
        let (tx, tw) = (r.x + icon + 10.0, (r.right() - r.x - icon - 10.0).max(10.0));
        let big = (r.h * 0.42).clamp(18.0, 56.0);
        let base = if compact { r.y + r.h * 0.5 + big * 0.3 } else { r.y + r.h * 0.42 };
        cx.fonts.draw_fit(&temp, tx, base, big, tw, 0.0, Weight::Bold, cx.fg());
        if compact {
            // a flat bar has room beside the temperature
            let used = cx.fonts.width(&temp, cx.fonts.fit_size(&temp, big, tw, Weight::Bold), Weight::Bold) + 10.0;
            if tw - used > 50.0 {
                let y = r.y + r.h * 0.5;
                cx.fonts.draw_fit(icons::describe(code), tx + used, y - 2.0, 13.0, tw - used, 0.0, Weight::Regular, cx.fg());
                let line = range.map_or(city.to_string(), |(hi, lo)| format!("{hi}° / {lo}° · {city}"));
                cx.fonts.draw_fit(&line, tx + used, y + 13.0, 12.0, tw - used, 0.0, Weight::Regular, cx.muted());
            }
            return;
        }
        let small = (r.h * 0.15).clamp(11.0, 16.0);
        let line = |text: &str, y: f32, size: f32, col| {
            // a little smaller rather than cut off
            let size = cx.fonts.fit_size(text, size, tw, Weight::Regular).max(size * 0.72);
            cx.fonts.draw_aligned(text, tx, y, tw, size, Align::Left, Weight::Regular, col);
        };
        // the city beside the temperature when both do not fit into one line
        let what = icons::describe(code);
        let both = format!("{what} · {city}");
        let together = cx.fonts.fit_size(&both, small, tw, Weight::Regular) >= small * 0.85;
        if !together {
            let used = cx.fonts.width(&temp, cx.fonts.fit_size(&temp, big, tw, Weight::Bold), Weight::Bold) + 12.0;
            cx.fonts.draw_fit(city, tx + used, base, small, (tw - used).max(10.0), 0.0, Weight::Regular, cx.muted());
        }
        line(if together { &both } else { what }, base + small + 6.0, small, cx.fg());
        let range = range.map_or(String::new(), |(hi, lo)| if ru { format!("Макс {hi}°  мин {lo}°") } else { format!("High {hi}°  Low {lo}°") });
        let mut feels = c["apparent_temperature"].as_f64().map_or(String::new(), |v| {
            format!("{} {}°", if ru { "Ощущается как" } else { "Feels like" }, deg(v, f))
        });
        if w.opt_bool("humidity", false) {
            if let Some(rh) = c["relative_humidity_2m"].as_f64().map(f64::round) {
                feels += &if ru { format!(" · влажность {rh}%") } else { format!(" · {rh}% humidity") };
            }
        }
        let line_y = base + 2.0 * small + 10.0;
        if r.h >= 76.0 {
            line(&range, line_y, small - 1.0, cx.muted());
            line(&feels, line_y + small + 3.0, small - 1.0, cx.muted());
        } else {
            let both = if range.is_empty() { feels } else { format!("{range} · {feels}") };
            line(&both, line_y, small - 1.0, cx.muted());
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, _pos: Vec2) -> Option<Action> {
        open_detail(cx, rect)
    }
}

/// Short weekday name of `YYYY-MM-DD`.
pub fn weekday(day: &str, ru: bool) -> String {
    const EN: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const RU: [&str; 7] = ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"];
    NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .map(|d| (if ru { RU } else { EN })[d.weekday().num_days_from_monday() as usize].to_string())
        .unwrap_or_default()
}

struct Forecast;

impl WidgetImpl for Forecast {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let d = match feed_or_message(w) {
            Ok(d) => d,
            Err(m) => return message(cx, r, &m),
        };
        let ru = is_ru();
        let daily = w.opt_str("mode") == Some("daily");
        let f = fahrenheit(w);
        let vertical = rect.h > rect.w * 0.9;
        let body_y = r.y + 20.0;
        let body = Rect::new(r.x, body_y, r.w, (r.bottom() - body_y).max(10.0));
        let cell = if vertical { 30.0 } else { 50.0 };
        let room = if vertical { body.h } else { body.w };
        let max_n = if daily { 7 } else { 12 };
        let n = ((room / cell).floor() as usize).clamp(3, max_n);

        // (label, code, is_day, temp text, low text, rain)
        struct Cell {
            label: String,
            code: i64,
            day: bool,
            t: String,
            lo: Option<String>,
            rain: Option<i64>,
        }
        let mut cells = Vec::new();
        if daily {
            let dd = &d["daily"];
            let times = dd["time"].as_array().cloned().unwrap_or_default();
            for i in 0..times.len().min(n) {
                let Some(hi) = dd["temperature_2m_max"][i].as_f64() else { break };
                cells.push(Cell {
                    label: match i {
                        0 => if ru { "Сегодня" } else { "Today" }.into(),
                        _ => weekday(times[i].as_str().unwrap_or(""), ru),
                    },
                    code: dd["weather_code"][i].as_i64().unwrap_or(-1),
                    day: true,
                    t: format!("{}°", deg(hi, f)),
                    lo: dd["temperature_2m_min"][i].as_f64().map(|l| format!("{}°", deg(l, f))),
                    rain: dd["precipitation_probability_max"][i].as_i64(),
                });
            }
        } else {
            let h = &d["hourly"];
            let times = h["time"].as_array().cloned().unwrap_or_default();
            let step = if n >= 10 { 1 } else { 2 };
            for k in 0..n {
                let i = k * step;
                let Some(t) = h["temperature_2m"][i].as_f64() else { break };
                cells.push(Cell {
                    label: if k == 0 { if ru {"Сейчас"} else {"Now"}.into() } else { times[i].as_str().unwrap_or("").get(11..13).unwrap_or("").to_string() },
                    code: h["weather_code"][i].as_i64().unwrap_or(-1),
                    day: h["is_day"][i].as_i64() != Some(0),
                    t: format!("{}°", deg(t, f)),
                    lo: None,
                    rain: h["precipitation_probability"][i].as_i64(),
                });
            }
        }
        let title = if ru { if daily {"Прогноз"} else {"По часам"} } else if !daily { "Next hours" } else if cells.len() >= 7 { "7-day forecast" } else { "Forecast" };
        title_row(cx, r, title, d["city"].as_str().unwrap_or(""));
        if cells.is_empty() {
            return message(cx, body, if ru { "Прогноза нет" } else { "No forecast" });
        }
        let rain = |c: &Cell| c.rain.filter(|p| *p >= 20).map(|p| format!("{p}%"));
        if vertical {
            let row = body.h / cells.len() as f32;
            let ts = (row * 0.42).clamp(11.0, 16.0);
            for (i, c) in cells.iter().enumerate() {
                let cy = body.y + row * (i as f32 + 0.5);
                let base = cy + ts * 0.35;
                cx.fonts.draw_fit(&c.label, body.x, base, ts, 46.0, 0.0, Weight::Regular, cx.muted());
                icons::draw(icons::classify(c.code), !c.day, body.x + 62.0, cy, (row * 0.8).min(28.0));
                let temp = match &c.lo {
                    Some(lo) => format!("{}  {}", c.t, lo),
                    None => c.t.clone(),
                };
                cx.fonts.draw_fit(&temp, body.x + 82.0, base, ts, (body.w - 82.0 - 34.0).max(20.0), 0.0, Weight::Bold, cx.fg());
                if let Some(rn) = rain(c) {
                    cx.fonts.draw_fit(&rn, body.right(), base, ts - 2.0, 32.0, 1.0, Weight::Regular, color(icons_rain()));
                }
            }
            return;
        }
        // columns: every row gets its share of the height, so nothing leaves the card
        let any_rain = cells.iter().any(|c| rain(c).is_some());
        let wet = any_rain && body.h >= if daily { 84.0 } else { 66.0 };
        let shares = [1.2, 2.0, 1.35, if daily { 1.15 } else { 0.0 }, if wet { 1.05 } else { 0.0 }];
        let unit = (body.h / shares.iter().sum::<f32>()).min(24.0);
        let top = body.y + (body.h - unit * shares.iter().sum::<f32>()) / 2.0;
        let cw = body.w / cells.len() as f32;
        // one size for all labels, "Today" included
        let label = cells.iter().fold(unit * 0.95, |s, c| s.min(cx.fonts.fit_size(&c.label, s, cw - 3.0, Weight::Regular)));
        // one size for the temperatures too, with air between "-10°" and "-11°"
        let degrees = cells.iter().fold(unit * 1.12, |s, c| s.min(cx.fonts.fit_size(&c.t, s, cw * 0.82, Weight::Bold)));
        for (i, c) in cells.iter().enumerate() {
            let mid = body.x + cw * (i as f32 + 0.5);
            let mut y = top;
            let mut next = |share: f32| {
                y += unit * share;
                y
            };
            cx.fonts.draw_fit(&c.label, mid, next(shares[0]) - unit * 0.3, label, cw, 0.5, Weight::Regular, cx.muted());
            let icon = (unit * 1.9).min(cw * 0.86);
            icons::draw(icons::classify(c.code), !c.day, mid, next(shares[1]) - unit, icon);
            cx.fonts.draw_fit(&c.t, mid, next(shares[2]) - unit * 0.26, degrees, cw, 0.5, Weight::Bold, cx.fg());
            if let Some(lo) = &c.lo {
                cx.fonts.draw_fit(lo, mid, next(shares[3]) - unit * 0.26, degrees * 0.85, cw * 0.86, 0.5, Weight::Regular, cx.muted());
            }
            if let (true, Some(rn)) = (wet, rain(c)) {
                cx.fonts.draw_fit(&rn, mid, next(shares[4]) - unit * 0.26, unit * 0.85, cw - 2.0, 0.5, Weight::Regular, color(icons_rain()));
            }
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, _pos: Vec2) -> Option<Action> {
        open_detail(cx, rect)
    }
}

fn icons_rain() -> [u8; 3] {
    [96, 165, 250]
}

pub fn parse_local(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").ok()
}

/// "7h 12m" for a number of minutes.
pub fn dur_text(minutes: i64, ru: bool) -> String {
    let m = minutes.max(0);
    if ru {
        return if m >= 60 { format!("{} ч {:02} м", m / 60, m % 60) } else { format!("{m} мин") };
    }
    if m >= 60 {
        format!("{}h {:02}m", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

/// Sun position inside the day: 0 at sunrise .. 1 at sunset (clamped).
pub fn day_fraction(now: NaiveDateTime, rise: NaiveDateTime, set: NaiveDateTime) -> f64 {
    let total = (set - rise).num_seconds() as f64;
    if total <= 0.0 {
        return 0.0;
    }
    (((now - rise).num_seconds() as f64) / total).clamp(0.0, 1.0)
}

/// The local time at the forecast's location from the phone's UTC clock.
pub fn local_now(utc_offset_seconds: i64) -> NaiveDateTime {
    let utc = chrono::DateTime::from_timestamp_millis(crate::core::clock::now_ms());
    utc.unwrap_or_default().naive_utc() + ChronoDuration::seconds(utc_offset_seconds)
}

fn moon_disc(cx: &DrawCtx, mid: (f32, f32), radius: f32, p: astro::Phase) {
    circle(mid.0, mid.1, radius, color(crate::core::model::mix(cx.pal.card(), cx.pal.fg, 0.2)));
    let lit = Color::new(0.93, 0.94, 0.88, 1.0);
    for (y, x0, x1) in astro::lit_spans(p, radius, 1.0) {
        line(mid.0 + x0, mid.1 + y, mid.0 + x1, mid.1 + y, 1.2, lit);
    }
}

struct SunMoon;

impl WidgetImpl for SunMoon {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let d = match feed_or_message(w) {
            Ok(d) => d,
            Err(m) => return message(cx, r, &m),
        };
        let day = &d["daily"];
        let rise = day["sunrise"][0].as_str().and_then(parse_local);
        let set = day["sunset"][0].as_str().and_then(parse_local);
        let ru = is_ru();
        let (Some(rise), Some(set)) = (rise, set) else {
            return message(cx, r, "Weather unavailable");
        };
        if set <= rise {
            return message(cx, r, "Weather unavailable");
        }
        let now = local_now(d["utc_offset_seconds"].as_i64().unwrap_or(0));
        let f = day_fraction(now, rise, set);
        let daylight = day["daylight_duration"][0].as_f64().map_or((set - rise).num_minutes(), |s| (s / 60.0) as i64);
        let mut sub = format!("{} {}", if ru { "День" } else { "Day" }, dur_text(daylight, ru));
        if let Some(uv) = day["uv_index_max"][0].as_f64() {
            sub += &format!(" · {} {}", if ru { "УФ" } else { "UV" }, uv.round());
        }
        title_row(cx, r, if ru { "Солнце и луна" } else { "Sun & moon" }, &sub);

        let p = astro::phase(crate::core::clock::now_ms() as f64);
        let compact = r.h < 110.0;
        let moon_h = if compact { 0.0 } else { 22.0 };
        let narrow = r.w < 260.0;
        // the times, and in a narrow tile the sentence below them
        let text_h = if narrow { 31.0 } else { 17.0 };
        let arc_area = Rect::new(r.x, r.y + 19.0, r.w, (r.h - 19.0 - text_h - moon_h).max(14.0));
        let a = (arc_area.w * 0.46).min(arc_area.h * 1.6);
        let b = (arc_area.h - 8.0).min(a * 0.8);
        let (mx, base) = (arc_area.x + arc_area.w / 2.0, arc_area.bottom() - 2.0);
        let pts = |t0: f32, t1: f32| -> Vec<(f32, f32)> {
            (0..=48)
                .map(|i| {
                    let th = std::f32::consts::PI * (1.0 - (t0 + (t1 - t0) * i as f32 / 48.0));
                    (mx + a * th.cos(), base - b * th.sin())
                })
                .collect()
        };
        polyline(&pts(0.0, 1.0), 3.0, cx.track());
        let sun_col = Color::new(0.98, 0.75, 0.14, 1.0);
        if f > 0.0 {
            polyline(&pts(0.0, f as f32), 3.0, sun_col);
        }
        line(mx - a - 6.0, base, mx + a + 6.0, base, 1.0, cx.muted());
        let night = now < rise || now > set;
        let sp = pts(f as f32, f as f32)[0];
        circle(sp.0, sp.1, 6.0, if night { cx.muted() } else { sun_col });

        let ty = arc_area.bottom() + 14.0;
        let hm = |t: NaiveDateTime| t.format("%H:%M").to_string();
        // drawn arrows: Android's text font has none
        crate::ui::shapes::arrow(r.x + 5.0, ty - 5.0, 8.0, true, cx.muted());
        crate::ui::shapes::arrow(r.right() - 5.0, ty - 5.0, 8.0, false, cx.muted());
        cx.fonts.draw_aligned(&hm(rise), r.x + 14.0, ty, r.w / 3.0, 13.0, Align::Left, Weight::Regular, cx.fg());
        cx.fonts.draw_aligned(&hm(set), r.x, ty, r.w - 14.0, 13.0, Align::Right, Weight::Regular, cx.fg());
        let mid_text = if now < rise {
            format!("{} {}", if ru { "Восход через" } else { "Rises in" }, dur_text((rise - now).num_minutes(), ru))
        } else if now > set {
            if ru { "Солнце зашло" } else { "After sunset" }.to_string()
        } else {
            let left = dur_text((set - now).num_minutes(), ru);
            if ru { format!("До заката {left}") } else { format!("{left} of light left") }
        };
        let (mid_y, room) = if narrow { (ty + 14.0, r.w) } else { (ty, r.w - 116.0) };
        cx.fonts.draw_fit(&mid_text, r.x + r.w / 2.0, mid_y, 13.0, room, 0.5, Weight::Bold, cx.fg());
        if !compact {
            let my = r.bottom() - 9.0;
            moon_disc(cx, (r.x + 9.0, my - 2.0), 8.0, p);
            let t = format!("{} · {}%", p.name(), (p.illum * 100.0).round());
            cx.fonts.draw_aligned(&t, r.x + 24.0, my + 3.0, r.w - 24.0, 13.0, Align::Left, Weight::Regular, cx.muted());
        }
    }
}

/// `(upper bound, label, colour)` of the European AQI bands.
pub const AQI_BANDS: [(f64, &str, [u8; 3]); 6] = [
    (20.0, "Good", [34, 197, 94]),
    (40.0, "Fair", [132, 204, 22]),
    (60.0, "Moderate", [234, 179, 8]),
    (80.0, "Poor", [249, 115, 22]),
    (100.0, "Very poor", [239, 68, 68]),
    (1e9, "Extremely poor", [168, 85, 247]),
];

/// Name of the band `aqi` falls into.
pub fn aqi_name(aqi: f64, ru: bool) -> &'static str {
    const RU: [&str; 6] = ["Хорошо", "Нормально", "Умеренно", "Плохо", "Очень плохо", "Опасно"];
    match AQI_BANDS.iter().position(|b| aqi <= b.0) {
        Some(i) if ru => RU[i],
        Some(i) => AQI_BANDS[i].1,
        None => "",
    }
}

pub fn aqi_band(aqi: f64) -> Option<(&'static str, [u8; 3])> {
    if !aqi.is_finite() || aqi < 0.0 {
        return None;
    }
    AQI_BANDS.iter().find(|b| aqi <= b.0).map(|b| (b.1, b.2))
}

struct Air;

impl WidgetImpl for Air {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let d = match feed_or_message(w) {
            Ok(d) => d,
            Err(m) => return message(cx, r, &m),
        };
        let ru = is_ru();
        let skip = title_row(cx, r, if ru { "Воздух" } else { "Air quality" }, d["city"].as_str().unwrap_or(""));
        let body = Rect::new(r.x, r.y + skip, r.w, r.h - skip);
        let band = d["aqi"].as_f64().and_then(aqi_band);
        let none = if ru { "Нет данных" } else { "Unavailable" };
        let (col, label) = match (band, d["aqi"].as_f64()) {
            (Some((_, c)), Some(v)) => (color(c), format!("{} · {}", aqi_name(v, ru), if ru { "индекс AQI" } else { "European AQI" })),
            _ => (cx.muted(), none.to_string()),
        };
        let chips: Vec<String> = [("PM2.5", "pm2_5"), ("PM10", "pm10"), ("O₃", "ozone"), ("NO₂", "no2")]
            .iter()
            .filter_map(|(n, k)| d[*k].as_f64().map(|v| format!("{n} {}", v.round())))
            .collect();
        let chip_h = if body.h > 62.0 && !chips.is_empty() { 24.0 } else { 0.0 };
        let main = Rect::new(body.x, body.y, body.w, body.h - chip_h);
        let big = (main.h * 0.75).clamp(20.0, 60.0);
        let value = d["aqi"].as_f64().filter(|_| band.is_some()).map_or("—".to_string(), |v| format!("{}", v.round()));
        let vw = cx.fonts.width(&value, big, Weight::Bold);
        cx.fonts.draw(&value, main.x, main.y + main.h / 2.0 + big * 0.35, big, Weight::Bold, col);
        let small = (main.h * 0.2).clamp(11.0, 15.0);
        cx.fonts.draw_aligned(&label, main.x + vw + 10.0, main.y + main.h / 2.0 + small * 0.35, (main.w - vw - 10.0).max(10.0), small, Align::Left, Weight::Regular, cx.fg());
        if chip_h > 0.0 {
            let mut x = body.x;
            let y = body.bottom() - chip_h + 3.0;
            for c in &chips {
                let cw = cx.fonts.width(c, 11.0, Weight::Regular) + 12.0;
                if x + cw > body.right() {
                    break;
                }
                rounded_rect(Rect::new(x, y, cw, 18.0), 9.0, cx.track());
                cx.fonts.draw(c, x + 6.0, y + 13.0, 11.0, Weight::Regular, cx.fg());
                x += cw + 6.0;
            }
        }
    }
}

struct Moon;

impl WidgetImpl for Moon {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, _w: &WidgetView) {
        let r = cx.inner(rect);
        let p = astro::phase(crate::core::clock::now_ms() as f64);
        let ru = is_ru();
        let skip = title_row(cx, r, if ru { "Луна" } else { "Moon" }, "");
        let body = Rect::new(r.x, r.y + skip, r.w, r.h - skip);
        let radius = (body.h.min(body.w * 0.4) / 2.0).max(14.0);
        moon_disc(cx, (body.x + radius, body.y + body.h / 2.0), radius, p);
        let tx = body.x + radius * 2.0 + 12.0;
        let tw = (body.right() - tx).max(10.0);
        let size = (body.h * 0.22).clamp(13.0, 20.0);
        let mut y = body.y + body.h / 2.0 - size * 0.3;
        let lines = if body.h > 60.0 { 3 } else { 2 };
        if lines == 2 {
            y -= size * 0.4;
        }
        cx.fonts.draw_fit(p.name(), tx, y, size, tw, 0.0, Weight::Bold, cx.fg());
        let lit = (p.illum * 100.0).round();
        cx.fonts.draw_fit(&if ru { format!("Освещена на {lit}%") } else { format!("{lit}% lit") }, tx, y + size * 1.3, size - 3.0, tw, 0.0, Weight::Regular, cx.muted());
        if lines == 3 {
            let (full, new) = p.days_to_full_and_new();
            let next = if p.waxing() { astro::next_text(true, full, ru) } else { astro::next_text(false, new, ru) };
            cx.fonts.draw_fit(&next, tx, y + size * 2.5, size - 4.0, tw, 0.0, Weight::Regular, cx.muted());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveDateTime {
        parse_local(s).unwrap()
    }

    #[test]
    fn temperature_units() {
        assert_eq!(deg(21.4, false), 21);
        assert_eq!(deg(0.0, true), 32);
        assert_eq!(deg(-3.2, false), -3);
        assert_eq!(deg(100.0, true), 212);
    }

    #[test]
    fn day_fraction_and_texts() {
        let (rise, set) = (t("2026-12-18T09:00"), t("2026-12-18T15:00"));
        assert_eq!(day_fraction(t("2026-12-18T06:00"), rise, set), 0.0);
        assert!((day_fraction(t("2026-12-18T12:00"), rise, set) - 0.5).abs() < 1e-9);
        assert_eq!(day_fraction(t("2026-12-18T20:00"), rise, set), 1.0);
        assert_eq!(dur_text(432, false), "7h 12m");
        assert_eq!(dur_text(9, false), "9m");
        assert_eq!(dur_text(-4, false), "0m");
        assert_eq!((dur_text(432, true), dur_text(9, true)), ("7 ч 12 м".into(), "9 мин".into()));
    }

    #[test]
    fn aqi_bands_follow_the_european_scale() {
        assert_eq!(aqi_band(10.0).unwrap().0, "Good");
        assert_eq!(aqi_band(20.0).unwrap().0, "Good");
        assert_eq!(aqi_band(34.0).unwrap().0, "Fair");
        assert_eq!(aqi_band(75.0).unwrap().0, "Poor");
        assert_eq!(aqi_band(130.0).unwrap().0, "Extremely poor");
        assert_eq!((aqi_name(34.0, false), aqi_name(34.0, true), aqi_name(130.0, true)), ("Fair", "Нормально", "Опасно"));
        assert!(aqi_band(f64::NAN).is_none());
        assert!(aqi_band(-1.0).is_none());
    }

    #[test]
    fn weekday_names() {
        assert_eq!(weekday("2026-12-18", false), "Fri");
        assert_eq!(weekday("2026-12-18", true), "Пт");
        assert_eq!(weekday("garbage", false), "");
    }
}
