//! The full-screen weather page. It grows out of a tapped `weather` or `forecast` widget and shows
//! all there is: now, the next hours, the days and the single values. A tap closes it.
//!
//! The shell calls [`is_open`] to pause its own gestures and [`frame`] once per frame.

#![allow(clippy::missing_const_for_thread_local)] // reported even for the `const` initializer

use std::cell::RefCell;
use std::collections::HashMap;

use chrono::NaiveDateTime;
use macroquad::prelude::{get_time, Color};
use rustbox_protocol::FeedEvent;
use serde_json::Value;

use super::astro::{self, Phase};
use super::icons;
use super::sky::{aqi_band, aqi_name, deg, dur_text, local_now, parse_local, weekday};
use crate::core::i18n::is_ru;
use crate::core::layout::{Insets, Rect};
use crate::core::model::{mix, Palette, Rgb};
use crate::ui::shapes::{circle, color, polyline, rounded_rect};
use crate::ui::sheet::{cross, Sheet};
use crate::ui::style;
use crate::ui::text::{Fonts, Weight};
use crate::widgets::WidgetView;

const RAIN: Rgb = [96, 165, 250];
const WARM: Rgb = [250, 191, 36];
const GAP: f32 = 6.0;

struct Session {
    feed: String,
    fahrenheit: bool,
    sheet: Sheet,
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

/// Open the page for the forecast this widget shows; `false` while there is none.
pub fn open(view: &WidgetView, from: Rect) -> bool {
    let Some(feed) = view.feed_ids().into_iter().find(|id| id.starts_with("weather:") && view.feed(id).is_some_and(|f| f.ok)) else {
        return false;
    };
    SESSION.with(|s| {
        *s.borrow_mut() = Some(Session {
            feed,
            fahrenheit: view.opt_str("unit") == Some("fahrenheit"),
            sheet: Sheet::new(from, view.time),
        });
    });
    true
}

pub fn is_open() -> bool {
    SESSION.with(|s| s.borrow().is_some())
}

/// Colour of a temperature between the coldest (0) and the warmest (1) of the week.
fn heat(t: f32) -> Rgb {
    const MILD: Rgb = [74, 222, 160];
    if t < 0.5 {
        mix(RAIN, MILD, t.max(0.0) * 2.0)
    } else {
        mix(MILD, WARM, (t.min(1.0) - 0.5) * 2.0)
    }
}

/// Where the parts go, before scrolling.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub now: Rect,
    pub hours: Rect,
    pub days: Rect,
    pub tiles: Rect,
    /// Total height; more than the screen's means it scrolls.
    pub height: f32,
    /// Text scale.
    pub scale: f32,
}

pub fn layout(w: f32, h: f32, insets: Insets) -> Layout {
    let area = Rect::new(
        insets.left + GAP,
        insets.top + GAP,
        w - insets.left - insets.right - 2.0 * GAP,
        h - insets.top - insets.bottom - 2.0 * GAP,
    );
    if w > h {
        let scale = (h / 392.0).min(w / 873.0).clamp(0.86, 1.7);
        let full = area.h.max(330.0 * scale);
        let left = (area.w * 0.25).clamp(168.0 * scale, 230.0 * scale);
        let x = area.x + left + GAP;
        let right = area.right() - x;
        let top = (full * 0.41).clamp(142.0 * scale, 210.0 * scale);
        let y = area.y + top + GAP;
        let rest = area.y + full - y;
        let days = (right - GAP) * 0.45;
        Layout {
            now: Rect::new(area.x, area.y, left, full),
            hours: Rect::new(x, area.y, right, top),
            days: Rect::new(x, y, days, rest),
            tiles: Rect::new(x + days + GAP, y, right - days - GAP, rest),
            height: full + insets.top + insets.bottom + 2.0 * GAP,
            scale,
        }
    } else {
        let scale = (w / 390.0).clamp(0.86, 1.7);
        let mut y = area.y;
        let mut next = |height: f32| {
            let r = Rect::new(area.x, y, area.w, height * scale);
            y = r.bottom() + GAP;
            r
        };
        let (now, hours, days, tiles) = (next(190.0), next(162.0), next(232.0), next(236.0));
        Layout { now, hours, days, tiles, height: tiles.bottom() + GAP + insets.bottom, scale }
    }
}

/// A column of the hourly strip.
#[derive(Debug, Clone, PartialEq)]
pub enum Hour {
    Weather { label: String, code: i64, night: bool, temp: f64, rain: Option<i64> },
    Sun { label: String, rise: bool },
}

/// `n` columns from now on, with sunrise and sunset at their place.
pub fn hours(d: &Value, n: usize, now_label: &str) -> Vec<Hour> {
    let h = &d["hourly"];
    let time = |i: usize| h["time"][i].as_str().and_then(parse_local);
    let now = d["current"]["time"].as_str().and_then(parse_local);
    let mut suns: Vec<(NaiveDateTime, bool)> = Vec::new();
    for (key, rise) in [("sunrise", true), ("sunset", false)] {
        for t in d["daily"][key].as_array().into_iter().flatten().take(3) {
            suns.extend(t.as_str().and_then(parse_local).map(|t| (t, rise)));
        }
    }
    let mut out = Vec::new();
    let mut i = 0;
    let mut before = now;
    while out.len() < n {
        let (Some(at), Some(temp)) = (time(i), h["temperature_2m"][i].as_f64()) else { break };
        // the first column is this moment, not the hour that began already
        let first = i == 0;
        if let (false, Some(b)) = (first, before) {
            if let Some((t, rise)) = suns.iter().find(|(t, _)| *t > b && *t <= at) {
                out.push(Hour::Sun { label: t.format("%H:%M").to_string(), rise: *rise });
                if out.len() == n {
                    break;
                }
            }
        }
        let c = &d["current"];
        out.push(Hour::Weather {
            label: if first { now_label.to_string() } else { at.format("%H").to_string() },
            code: if first { &c["weather_code"] } else { &h["weather_code"][i] }.as_i64().unwrap_or(-1),
            night: if first { &c["is_day"] } else { &h["is_day"][i] }.as_i64() == Some(0),
            temp: if first { c["temperature_2m"].as_f64().unwrap_or(temp) } else { temp },
            rain: h["precipitation_probability"][i].as_i64(),
        });
        before = if first { now } else { Some(at) };
        i += 1;
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    pub label: String,
    pub code: i64,
    pub rain: Option<i64>,
    pub low: f64,
    pub high: f64,
}

pub fn days(d: &Value, ru: bool) -> Vec<Day> {
    let t = &d["daily"];
    (0..7)
        .map_while(|i| {
            Some(Day {
                label: match i {
                    0 => if ru { "Сегодня" } else { "Today" }.to_string(),
                    _ => weekday(t["time"][i].as_str()?, ru),
                },
                code: t["weather_code"][i].as_i64().unwrap_or(-1),
                rain: t["precipitation_probability_max"][i].as_i64(),
                low: t["temperature_2m_min"][i].as_f64()?,
                high: t["temperature_2m_max"][i].as_f64()?,
            })
        })
        .collect()
}

/// One value with its name.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub icon: &'static str,
    pub label: &'static str,
    pub value: String,
    pub note: String,
    pub tint: Option<Rgb>,
}

/// Compass point the wind comes from.
fn compass(degrees: f64, ru: bool) -> &'static str {
    const EN: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    const RU: [&str; 8] = ["С", "СВ", "В", "ЮВ", "Ю", "ЮЗ", "З", "СЗ"];
    let i = ((degrees.rem_euclid(360.0) / 45.0).round() as usize) % 8;
    if ru { RU[i] } else { EN[i] }
}

/// The single values; a value the PC did not send is left out.
pub fn tiles(d: &Value, air: Option<&Value>, now: NaiveDateTime, moon: Phase, fahrenheit: bool, ru: bool) -> Vec<Tile> {
    let say = |en: &'static str, r: &'static str| if ru { r } else { en };
    let (c, n) = (&d["current"], &d["now"]);
    let mut out = Vec::new();
    let mut add = |icon, label, value: String, note: String, tint| out.push(Tile { icon, label, value, note, tint });
    if let Some(v) = c["wind_speed_10m"].as_f64() {
        // miles for the people who read Fahrenheit
        let show = |v: f64| if fahrenheit { (v * 2.236_94).round() } else { v.round() };
        let mut note = c["wind_direction_10m"].as_f64().map_or(String::new(), |a| compass(a, ru).to_string());
        if let Some(g) = c["wind_gusts_10m"].as_f64().filter(|g| show(*g) > show(v)) {
            note += &format!("{}{} {}", if note.is_empty() { "" } else { ", " }, say("gusts", "порывы"), show(g));
        }
        add("wind", say("Wind", "Ветер"), format!("{} {}", show(v), if fahrenheit { "mph" } else { say("m/s", "м/с") }), note, None);
    }
    if let Some(v) = c["relative_humidity_2m"].as_f64() {
        let note = match v {
            v if v < 30.0 => say("dry air", "сухой воздух"),
            v if v <= 65.0 => say("comfortable", "комфортно"),
            _ => say("humid", "влажно"),
        };
        add("drop", say("Humidity", "Влажность"), format!("{}%", v.round()), note.into(), None);
    }
    let max = d["daily"]["uv_index_max"][0].as_f64();
    if let Some(v) = n["uv"].as_f64().or(max) {
        let v = v.round();
        let (band, tint) = match v {
            v if v < 3.0 => (say("low", "низкий"), None),
            v if v < 6.0 => (say("moderate", "умеренный"), Some([234, 179, 8])),
            v if v < 8.0 => (say("high", "высокий"), Some([249, 115, 22])),
            v if v < 11.0 => (say("very high", "очень высокий"), Some([239, 68, 68])),
            _ => (say("extreme", "опасный"), Some([168, 85, 247])),
        };
        let note = match max.map(f64::round).filter(|m| *m > v) {
            Some(m) => format!("{band}, {} {m}", say("up to", "днём до")),
            None => band.to_string(),
        };
        add("sun", say("UV index", "УФ-индекс"), format!("{v}"), note, tint);
    }
    if let Some(v) = c["pressure_msl"].as_f64() {
        let note = n["pressure_trend"].as_f64().map_or("", |t| match t {
            t if t >= 3.0 => say("rising fast", "быстро растёт"),
            t if t >= 1.0 => say("rising", "растёт"),
            t if t <= -3.0 => say("falling fast", "быстро падает"),
            t if t <= -1.0 => say("falling", "падает"),
            _ => say("steady", "не меняется"),
        });
        add("gauge", say("Pressure", "Давление"), format!("{} {}", v.round(), say("hPa", "гПа")), note.into(), None);
    }
    if let Some(v) = n["visibility"].as_f64() {
        let value = if v < 1000.0 {
            format!("{} {}", (v / 100.0).round() * 100.0, say("m", "м"))
        } else {
            format!("{} {}", (v / 1000.0).round(), say("km", "км"))
        };
        let note = match v {
            v if v >= 10_000.0 => say("good", "хорошая"),
            v if v >= 4_000.0 => say("fair", "средняя"),
            v if v >= 1_000.0 => say("poor", "плохая"),
            _ => say("fog", "туман"),
        };
        add("eye", say("Visibility", "Видимость"), value, note.into(), None);
    }
    if let Some(v) = n["dew_point"].as_f64() {
        let note = match v {
            v if v < 10.0 => say("dry", "сухо"),
            v if v < 16.0 => say("pleasant", "приятно"),
            v if v < 21.0 => say("humid", "влажно"),
            _ => say("muggy", "душно"),
        };
        add("thermo", say("Dew point", "Точка росы"), format!("{}°", deg(v, fahrenheit)), note.into(), None);
    }
    if let Some((aqi, (_, tint))) = air.and_then(|a| a["aqi"].as_f64()).and_then(|v| Some((v, aqi_band(v)?))) {
        let part = |key: &str| air.and_then(|a| a[key].as_f64()).map(|v| v.round().to_string());
        let note = match (part("pm2_5"), part("pm10")) {
            (Some(a), Some(b)) => format!("PM2.5 {a}, PM10 {b}"),
            _ => format!("AQI {}", aqi.round()),
        };
        add("leaf", say("Air", "Воздух"), aqi_name(aqi, ru).to_string(), note, Some(tint));
    }
    let sun = |key: &str| d["daily"][key][0].as_str().and_then(parse_local);
    if let (Some(rise), Some(set)) = (sun("sunrise"), sun("sunset")) {
        let left = |t: NaiveDateTime| dur_text((t - now).num_minutes(), ru);
        let note = if now < rise {
            format!("{} {}", say("rises in", "восход через"), left(rise))
        } else if now < set {
            format!("{} {}", say("sets in", "закат через"), left(set))
        } else {
            format!("{} {}", say("day was", "день длился"), dur_text((set - rise).num_minutes(), ru))
        };
        add("sunrise", say("Sun", "Солнце"), format!("{} – {}", rise.format("%H:%M"), set.format("%H:%M")), note, None);
    }
    let lit = format!("{} {}%", say("lit", "освещена на"), (moon.illum * 100.0).round());
    add("moon", say("Moon", "Луна"), moon.name_in(ru).to_string(), lit, None);
    out
}

/// Draws with the page's text scale.
struct Pen<'a> {
    fonts: &'a Fonts,
    pal: Palette,
    s: f32,
    radius: f32,
}

impl Pen<'_> {
    fn fg(&self) -> Color {
        color(self.pal.fg)
    }
    fn muted(&self) -> Color {
        color(self.pal.muted())
    }
    fn card(&self, r: Rect) {
        style::card(r, self.radius, &self.pal);
    }
    /// Text of at most `w`, shrunk when it is longer.
    #[allow(clippy::too_many_arguments)]
    fn text(&self, text: &str, x: f32, y: f32, size: f32, w: f32, anchor: f32, weight: Weight, col: Color) {
        self.fonts.draw_fit(text, x, y, size * self.s, w, anchor, weight, col);
    }

    fn now(&self, r: Rect, d: &Value, f: bool, ru: bool, wide: bool) {
        let s = self.s;
        let c = &d["current"];
        let (x, w) = (r.x + 6.0 * s, r.w - 12.0 * s);
        cross(r.right() - 12.0 * s, r.y + 14.0 * s, s, &self.pal);
        self.text(d["city"].as_str().unwrap_or(""), x, r.y + 20.0 * s, 17.0, w - 26.0 * s, 0.0, Weight::Bold, self.fg());
        let size = 62.0 * s;
        let row = r.y + 34.0 * s;
        let temp = format!("{}°", deg(c["temperature_2m"].as_f64().unwrap_or(0.0), f));
        self.text(&temp, x, row + size * 0.78, 58.0, w - size - 8.0 * s, 0.0, Weight::Bold, self.fg());
        let night = c["is_day"].as_i64() == Some(0);
        let code = c["weather_code"].as_i64().unwrap_or(-1);
        icons::draw(icons::classify(code), night, r.right() - size * 0.55 - 6.0 * s, row + size * 0.5, size);
        let mut y = row + size + 20.0 * s;
        let mut say = |text: String, size: f32, weight, col| {
            self.text(&text, x, y, size, w, 0.0, weight, col);
            y += (size + 6.5) * s;
        };
        say(icons::describe_in(code, ru).to_string(), 17.0, Weight::Bold, self.fg());
        let day = &d["daily"];
        if let (Some(hi), Some(lo)) = (day["temperature_2m_max"][0].as_f64(), day["temperature_2m_min"][0].as_f64()) {
            let (hi, lo) = (deg(hi, f), deg(lo, f));
            say(if ru { format!("Макс {hi}°, мин {lo}°") } else { format!("High {hi}°, low {lo}°") }, 14.0, Weight::Regular, self.fg());
        }
        if let Some(v) = c["apparent_temperature"].as_f64() {
            let v = deg(v, f);
            say(if ru { format!("Ощущается как {v}°") } else { format!("Feels like {v}°") }, 14.0, Weight::Regular, self.fg());
        }
        let was = &d["yesterday"];
        if let (Some(hi), Some(lo)) = (was["max"].as_f64(), was["min"].as_f64()) {
            let (hi, lo) = (deg(hi, f), deg(lo, f));
            say(if ru { format!("Вчера {hi}° и {lo}°") } else { format!("Yesterday {hi}° and {lo}°") }, 12.5, Weight::Regular, self.muted());
        }
        if wide {
            let at = c["time"].as_str().and_then(|t| t.get(11..16)).unwrap_or("");
            let lines = if ru { [format!("Обновлено в {at}"), "Данные Open-Meteo".into()] } else { [format!("Updated {at}"), "Data by Open-Meteo".into()] };
            for (i, l) in lines.iter().enumerate() {
                self.text(l, x, r.bottom() - (22.0 - 15.0 * i as f32) * s, 11.0, w, 0.0, Weight::Regular, self.muted());
            }
        }
    }

    fn hours(&self, r: Rect, d: &Value, f: bool, ru: bool) {
        let s = self.s;
        self.card(r);
        let inner = Rect::new(r.x + 6.0 * s, r.y + 4.0 * s, r.w - 12.0 * s, r.h - 8.0 * s);
        let n = ((inner.w / (47.0 * s)).floor() as usize).clamp(4, 24);
        let list = hours(d, n, if ru { "Сейчас" } else { "Now" });
        if list.is_empty() {
            return;
        }
        let cw = inner.w / list.len() as f32;
        let temps: Vec<f64> = list.iter().filter_map(|h| if let Hour::Weather { temp, .. } = h { Some(*temp) } else { None }).collect();
        let (lo, hi) = temps.iter().fold((f64::MAX, f64::MIN), |(a, b), t| (a.min(*t), b.max(*t)));
        let icon = 27.0 * s;
        let icon_y = inner.y + 22.0 * s + icon / 2.0;
        let temp_y = icon_y + icon / 2.0 + 17.0 * s;
        let rain_y = inner.bottom() - 5.0 * s;
        let curve = Rect::new(0.0, temp_y + 9.0 * s, 0.0, (rain_y - 15.0 * s - temp_y - 9.0 * s).max(4.0));
        let mut dots = Vec::new();
        for (i, h) in list.iter().enumerate() {
            let x = inner.x + cw * (i as f32 + 0.5);
            let label = |text: &str, col| self.text(text, x, inner.y + 15.0 * s, 12.5, cw - 3.0, 0.5, Weight::Regular, col);
            match h {
                Hour::Sun { label: at, rise } => {
                    label(at, color(WARM));
                    crate::ui::icons::draw(if *rise { "sunrise" } else { "sunset" }, x, icon_y, icon * 0.86, color(WARM));
                    let word = match (*rise, ru) {
                        (true, true) => "восход",
                        (false, true) => "закат",
                        (true, false) => "sunrise",
                        (false, false) => "sunset",
                    };
                    self.text(word, x, temp_y, 12.0, cw - 3.0, 0.5, Weight::Regular, color(WARM));
                }
                Hour::Weather { label: at, code, night, temp, rain } => {
                    label(at, if i == 0 { self.fg() } else { self.muted() });
                    icons::draw(icons::classify(*code), *night, x, icon_y, icon);
                    self.text(&format!("{}°", deg(*temp, f)), x, temp_y, 15.0, cw - 3.0, 0.5, Weight::Bold, self.fg());
                    let up = if hi > lo { ((temp - lo) / (hi - lo)) as f32 } else { 0.5 };
                    dots.push((x, curve.bottom() - up * curve.h));
                    if let Some(p) = rain {
                        let col = if *p >= 20 { color(RAIN) } else { self.muted() };
                        self.text(&format!("{p}%"), x, rain_y, 12.0, cw - 3.0, 0.5, Weight::Regular, col);
                    }
                }
            }
        }
        polyline(&dots, 2.0 * s, color(mix(self.pal.card(), WARM, 0.8)));
        for (x, y) in dots {
            circle(x, y, 2.6 * s, color(WARM));
        }
    }

    fn days(&self, r: Rect, d: &Value, f: bool, ru: bool) {
        let s = self.s;
        self.card(r);
        let list = days(d, ru);
        if list.is_empty() {
            return;
        }
        let (lo, hi) = list.iter().fold((f64::MAX, f64::MIN), |(a, b), d| (a.min(d.low), b.max(d.high)));
        let span = (hi - lo).max(1.0);
        let row = (r.h - 10.0 * s) / list.len() as f32;
        let (x, right) = (r.x + 10.0 * s, r.right() - 10.0 * s);
        for (i, day) in list.iter().enumerate() {
            let cy = r.y + 5.0 * s + row * (i as f32 + 0.5);
            let base = cy + 5.0 * s;
            let icon = (row * 0.86).min(24.0 * s);
            self.text(&day.label, x, base, 14.0, 58.0 * s, 0.0, if i == 0 { Weight::Bold } else { Weight::Regular }, self.fg());
            icons::draw(icons::classify(day.code), false, x + 74.0 * s, cy, icon);
            if let Some(p) = day.rain {
                let col = if p >= 20 { color(RAIN) } else { self.muted() };
                self.text(&format!("{p}%"), x + 122.0 * s, base, 12.5, 32.0 * s, 1.0, Weight::Regular, col);
            }
            self.text(&format!("{}°", deg(day.low, f)), x + 157.0 * s, base, 14.0, 34.0 * s, 1.0, Weight::Regular, self.muted());
            self.text(&format!("{}°", deg(day.high, f)), right, base, 14.0, 34.0 * s, 1.0, Weight::Bold, self.fg());
            let bar = Rect::new(x + 165.0 * s, cy - 2.0 * s, right - 38.0 * s - x - 165.0 * s, 4.0 * s);
            if bar.w > 20.0 {
                let at = |t: f64| bar.x + bar.w * ((t - lo) / span) as f32;
                rounded_rect(bar, bar.h / 2.0, color(mix(self.pal.card(), self.pal.fg, 0.12)));
                let fill = Rect::new(at(day.low), bar.y, (at(day.high) - at(day.low)).max(bar.h), bar.h);
                rounded_rect(fill, bar.h / 2.0, color(heat((((day.low + day.high) / 2.0 - lo) / span) as f32)));
            }
        }
    }

    fn tiles(&self, r: Rect, list: &[Tile]) {
        let s = self.s;
        let cols = 3;
        let rows = list.len().div_ceil(cols).max(1);
        let (tw, th) = ((r.w - GAP * (cols - 1) as f32) / cols as f32, (r.h - GAP * (rows - 1) as f32) / rows as f32);
        for (i, t) in list.iter().enumerate() {
            let cell = Rect::new(r.x + (tw + GAP) * (i % cols) as f32, r.y + (th + GAP) * (i / cols) as f32, tw, th);
            self.card(cell);
            let (x, w) = (cell.x + 8.0 * s, cell.w - 14.0 * s);
            // three lines, centred in the tile
            let top = cell.y + (cell.h - 47.0 * s) / 2.0;
            let icon = 14.0 * s;
            let tint = crate::ui::icons::tint(t.icon).unwrap_or(self.muted());
            crate::ui::icons::draw(t.icon, x + icon / 2.0, top + 6.0 * s, icon, tint);
            self.text(t.label, x + icon + 5.0 * s, top + 10.5 * s, 12.0, w - icon - 5.0 * s, 0.0, Weight::Regular, self.muted());
            self.text(&t.value, x, top + 30.5 * s, 17.0, w, 0.0, Weight::Bold, t.tint.map_or(self.fg(), color));
            self.text(&t.note, x, top + 46.0 * s, 11.5, w, 0.0, Weight::Regular, self.muted());
        }
    }
}

/// Draw the page and handle its touches.
pub fn frame(fonts: &Fonts, pal: Palette, radius: f32, feeds: &HashMap<String, FeedEvent>, screen: (f32, f32), insets: Insets) {
    let (w, h) = screen;
    let now = get_time();
    let done = SESSION.with(|cell| {
        let mut slot = cell.borrow_mut();
        let Some(sess) = slot.as_mut() else { return false };
        let data = feeds.get(&sess.feed).filter(|f| f.ok).map(|f| &f.data);
        let l = layout(w, h, insets);
        let most = (l.height - h).max(0.0);

        if sess.sheet.touch(now, most).is_some() {
            sess.sheet.close(now);
        }
        let Some(d) = data else { return true };
        !sess.sheet.draw(now, screen, &pal, || {
            let ru = is_ru();
            let f = sess.fahrenheit;
            let up = |r: Rect| sess.sheet.scrolled(r);
            let pen = Pen { fonts, pal, s: l.scale, radius };
            let air = sess.feed.strip_prefix("weather:").and_then(|p| feeds.get(&format!("air:{p}"))).filter(|a| a.ok).map(|a| &a.data);
            let here = local_now(d["utc_offset_seconds"].as_i64().unwrap_or(0));
            let moon = astro::phase(crate::core::clock::now_ms() as f64);
            pen.now(up(l.now), d, f, ru, w > h);
            pen.hours(up(l.hours), d, f, ru);
            pen.days(up(l.days), d, f, ru);
            pen.tiles(up(l.tiles), &tiles(d, air, here, moon, f, ru));
        })
    });
    if done {
        SESSION.with(|s| *s.borrow_mut() = None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        let time: Vec<String> = (15..24).map(|h| format!("2026-12-25T{h}:00")).chain((0..17).map(|h| format!("2026-12-26T{h:02}:00"))).collect();
        json!({
            "city": "Пусан", "utc_offset_seconds": 32400,
            "current": { "time": "2026-12-25T15:15", "temperature_2m": 0.7, "apparent_temperature": -6.9, "weather_code": 1, "is_day": 1,
                         "relative_humidity_2m": 54, "pressure_msl": 1020.3, "wind_speed_10m": 6.6, "wind_direction_10m": 310.0, "wind_gusts_10m": 12.2 },
            "now": { "visibility": 24140.0, "dew_point": -7.4, "uv": 0.8, "pressure_trend": 3.1 },
            "hourly": { "time": time, "temperature_2m": (0..26).map(|i| 1.0 - i as f64 * 0.5).collect::<Vec<_>>(),
                        "weather_code": vec![3; 26], "precipitation_probability": vec![20; 26], "is_day": vec![1; 26] },
            "daily": { "time": ["2026-12-25", "2026-12-26"], "weather_code": [3, 0], "temperature_2m_max": [4.0, -5.0], "temperature_2m_min": [-7.0, -10.0],
                       "precipitation_probability_max": [30, 10], "sunrise": ["2026-12-25T07:42", "2026-12-26T07:43"],
                       "sunset": ["2026-12-25T17:20", "2026-12-26T17:21"], "uv_index_max": [2.4, 2.5] }
        })
    }

    #[test]
    fn the_strip_starts_now_and_shows_the_sunset_in_order() {
        let list = hours(&sample(), 5, "Now");
        let labels: Vec<&str> = list.iter().map(|h| match h { Hour::Weather { label, .. } | Hour::Sun { label, .. } => label.as_str() }).collect();
        assert_eq!(labels, ["Now", "16", "17", "17:20", "18"]);
        assert_eq!(list[3], Hour::Sun { label: "17:20".into(), rise: false });
        let Hour::Weather { temp, code, .. } = &list[0] else { panic!() };
        assert_eq!((*temp, *code), (0.7, 1), "now is the current weather, not the forecast for the past hour");
        let day = hours(&sample(), 24, "Now");
        assert_eq!(day.len(), 24);
        assert!(day.contains(&Hour::Sun { label: "07:43".into(), rise: true }));
        assert!(hours(&json!({}), 5, "Now").is_empty());
    }

    #[test]
    fn days_stop_where_the_forecast_does() {
        let d = days(&sample(), false);
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].label.as_str(), d[1].label.as_str()), ("Today", "Sat"));
        assert_eq!((d[1].low, d[1].high, d[1].rain), (-10.0, -5.0, Some(10)));
        assert_eq!(days(&sample(), true)[1].label, "Сб");
    }

    #[test]
    fn tiles_describe_the_values() {
        let at = |t: &str| parse_local(t).unwrap();
        let moon = Phase { age: 16.0, illum: 0.98 };
        let air = json!({ "aqi": 34.0, "pm2_5": 13.2, "pm10": 24.0 });
        let list = tiles(&sample(), Some(&air), at("2026-12-25T15:15"), moon, false, true);
        let get = |label: &str| list.iter().find(|t| t.label == label).map(|t| (t.value.as_str(), t.note.as_str())).unwrap();
        assert_eq!(list.len(), 9);
        assert_eq!(get("Ветер"), ("7 м/с", "СЗ, порывы 12"));
        assert_eq!(get("Влажность"), ("54%", "комфортно"));
        assert_eq!(get("УФ-индекс"), ("1", "низкий, днём до 2"));
        assert_eq!(get("Давление"), ("1020 гПа", "быстро растёт"));
        assert_eq!(get("Видимость"), ("24 км", "хорошая"));
        assert_eq!(get("Точка росы"), ("-7°", "сухо"));
        assert_eq!(get("Воздух"), ("Нормально", "PM2.5 13, PM10 24"));
        assert_eq!(get("Солнце"), ("07:42 – 17:20", "закат через 2 ч 05 м"));
        let us = tiles(&sample(), None, at("2026-12-25T18:00"), moon, true, false);
        assert_eq!(us[0].value, "15 mph");
        assert_eq!(us.iter().find(|t| t.label == "Sun").unwrap().note, "day was 9h 38m");
        // an older PC program sends less: only what is there is shown
        let old = json!({ "current": { "temperature_2m": 1.0, "relative_humidity_2m": 80 } });
        let labels: Vec<&str> = tiles(&old, None, at("2026-12-25T18:00"), moon, false, false).iter().map(|t| t.label).collect();
        assert_eq!(labels, ["Humidity", "Moon"]);
    }

    #[test]
    fn parts_fit_the_screen_without_overlap() {
        let phone = Insets { left: 32.0, right: 32.0, top: 4.0, bottom: 4.0 };
        for (w, h) in [(873.0, 393.0), (780.0, 360.0), (1280.0, 800.0), (640.0, 360.0)] {
            let l = layout(w, h, phone);
            assert!(l.height <= h + 0.5, "{w}x{h} must not scroll: {}", l.height);
            for r in [l.now, l.hours, l.days, l.tiles] {
                assert!(r.x >= 32.0 && r.right() <= w - 32.0 && r.y >= 4.0 && r.bottom() <= h - 4.0 + 0.5, "{w}x{h} {r:?}");
            }
            assert!(l.now.right() < l.hours.x && l.hours.bottom() < l.days.y && l.days.right() < l.tiles.x);
        }
        let l = layout(393.0, 873.0, Insets { left: 4.0, right: 4.0, top: 28.0, bottom: 14.0 });
        assert!(l.now.bottom() < l.hours.y && l.hours.bottom() < l.days.y && l.days.bottom() < l.tiles.y);
        assert!(l.height >= l.tiles.bottom());
    }

}
