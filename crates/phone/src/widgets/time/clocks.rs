//! `clock`, `analog`, `worldclock` and `wordclock`.

use chrono::{Datelike, NaiveDateTime, Timelike};
use macroquad::prelude::Color;

use super::clockmath::*;
use super::ui::{centered, small};
use crate::core::layout::Rect;
use crate::core::model::mix;
use crate::ui::shapes::{circle, color, line, ring, with_alpha};
use crate::ui::text::Weight;
use crate::widgets::{DrawCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("clock", || Box::new(Clock));
    reg.register("analog", || Box::new(Analog));
    reg.register("worldclock", || Box::new(WorldClock));
    reg.register("wordclock", || Box::new(WordClock));
}

/// Local civil time of this frame.
fn now_civil() -> NaiveDateTime {
    local_civil(now_ms())
}

// ------------------------------------------------------------------ clock

/// Short English text of an Open-Meteo weather code.
pub fn weather_text(code: i64) -> &'static str {
    match code {
        0 => "Clear",
        1 => "Mostly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 | 48 => "Fog",
        51..=57 => "Drizzle",
        61..=67 => "Rain",
        71..=77 => "Snow",
        80..=82 => "Showers",
        85 | 86 => "Snow showers",
        95..=99 => "Thunderstorm",
        _ => "",
    }
}

/// "PC" status line: `CPU 24%  RAM 51%  up 3h 12m`.
pub fn status_line(w: &WidgetView) -> String {
    let mut line = match w.state {
        Some(s) => {
            let up = fmt_dur(s.uptime_s as i64 * 1000);
            format!("CPU {:.0}%  ·  RAM {:.0}%  ·  up {up}", s.cpu.total, s.ram.percent)
        }
        None => String::new(),
    };
    // AI quota line (feed `quotas:<providers>|<status>` of the ai-code group)
    let quotas = w
        .feed_ids()
        .into_iter()
        .find(|id| id.starts_with("quotas:"))
        .and_then(|id| w.feed(&id).filter(|f| f.ok).and_then(|f| crate::widgets::ai_code::common::quota_line(&f.data)));
    if let Some(q) = quotas {
        if !line.is_empty() {
            line.push_str("  ·  ");
        }
        line.push_str(&q);
    }
    line
}

/// "18°  Partly cloudy" from the `weather:<location>` feed, if any.
pub fn weather_line(w: &WidgetView) -> Option<String> {
    let d = w.first_feed_data()?;
    let t = d["current"]["temperature_2m"].as_f64()?;
    let code = d["current"]["weather_code"].as_i64().unwrap_or(-1);
    let text = if crate::core::i18n::is_ru() {
        crate::widgets::weather_personal::icons::describe(code).trim_start_matches('-')
    } else {
        weather_text(code)
    };
    let city = d["city"].as_str().unwrap_or("");
    let mut s = format!("{}°", t.round());
    if !text.is_empty() {
        s.push_str("  ");
        s.push_str(text);
    }
    if !city.is_empty() {
        s.push_str("  ·  ");
        s.push_str(city);
    }
    Some(s)
}


struct Clock;

impl WidgetImpl for Clock {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        if r.w < 8.0 || r.h < 8.0 {
            return;
        }
        let t = now_civil();
        let h24 = w.opt_bool("hour24", true);
        let show_date = w.opt_bool("show_date", true) && w.opt_bool("date", true);
        let seconds = w.opt_bool("show_seconds", false);
        let align = if cx.pal.card_style == crate::core::model::CardStyle::Classic { "start" } else { "center" };
        let center = w.opt_str("align").unwrap_or(align) != "start";
        let blink = w.opt_bool("blinkColon", true);
        let status = w.opt_bool("status", true).then(|| status_line(w)).filter(|s| !s.is_empty());
        let weather = if w.opt_bool("weather", true) { weather_line(w) } else { None };

        let small_sz = (r.h * 0.13).clamp(9.0, 16.0);
        let mut top = r.y;
        if let Some(s) = &status {
            // Keep complete readings. Drop uptime first when the subscription status needs room.
            let mut fields: Vec<_> = s.split("  ·  ").collect();
            let sz = (small_sz * 0.9).min(13.0);
            let mut line = fields.join("  ·  ");
            while fields.len() > 1 && cx.fonts.width(&line, sz, Weight::Regular) > r.w {
                fields.remove(2.min(fields.len()-1));
                line = fields.join("  ·  ");
            }
            cx.fonts.draw_fit(&line, if center {r.x + r.w/2.0} else {r.x}, top + sz, sz, r.w,
                if center {0.5} else {0.0}, Weight::Regular, cx.muted());
            top += sz * 1.5;
        }
        let mut bottom = r.bottom();
        if let Some(wx) = &weather {
            let sz = small_sz;
            cx.fonts.draw_aligned(
                wx,
                r.x,
                bottom - sz * 0.2,
                r.w,
                sz,
                if center { crate::ui::text::Align::Center } else { crate::ui::text::Align::Left },
                Weight::Regular,
                cx.fg(),
            );
            bottom -= sz * 1.7;
        }
        let date_h = if show_date { small_sz * 1.6 } else { 0.0 };
        let area_h = (bottom - top - date_h).max(10.0);
        // time pieces: HH : MM [: SS] [AM]
        let (hh, ap) = if h24 {
            (format!("{:02}", t.hour()), String::new())
        } else {
            (
                format!("{}", (t.hour() + 11) % 12 + 1),
                (if t.hour() < 12 { " AM" } else { " PM" }).to_string(),
            )
        };
        let mm = format!("{:02}", t.minute());
        let ss = if seconds {
            format!(":{:02}", t.second())
        } else {
            String::new()
        };
        let full = format!("{hh}:{mm}{ss}{ap}");
        let size = cx.fonts.fit_size(&full, (area_h * 0.88).clamp(14.0, 110.0), r.w, Weight::Regular);
        let total_w = cx.fonts.width(&full, size, Weight::Regular);
        let x0 = if center { r.x + (r.w - total_w) / 2.0 } else { r.x };
        let base = top + area_h / 2.0 + size * 0.32;
        let dim = blink && t.second() % 2 == 1;
        let fg = cx.fg();
        let colon_col = if dim { with_alpha(cx.pal.fg, 0.25) } else { fg };
        let wd = |s: &str| cx.fonts.width(s, size, Weight::Regular);
        let mut x = x0;
        cx.fonts.draw(&hh, x, base, size, Weight::Regular, fg);
        x += wd(&hh);
        cx.fonts.draw(":", x, base, size, Weight::Regular, colon_col);
        x += wd(":");
        cx.fonts.draw(&mm, x, base, size, Weight::Regular, fg);
        x += wd(&mm);
        if !ss.is_empty() {
            cx.fonts.draw(&ss, x, base, size, Weight::Regular, fg);
            x += wd(&ss);
        }
        if !ap.is_empty() {
            cx.fonts.draw(&ap, x, base, size * 0.5, Weight::Regular, cx.muted());
        }
        if show_date {
            let long = fmt_long_date(t.date());
            let readable = cx.fonts.width(&long, 8.0, Weight::Regular) <= r.w;
            cx.fonts.draw_fit(
                &if readable { long } else { fmt_short_date(t.date()) },
                if center { r.x + r.w / 2.0 } else { r.x },
                base + small_sz * 1.6,
                small_sz * 1.1,
                r.w,
                if center { 0.5 } else { 0.0 },
                Weight::Regular,
                cx.muted(),
            );
        }
    }
}

// ------------------------------------------------------------------ analog

struct Analog;

/// Hand angles in radians clockwise from 12 for `(hour, minute, second)`.
pub fn hand_angles(h: u32, m: u32, s: u32) -> (f32, f32, f32) {
    let tau = std::f32::consts::TAU;
    (
        ((h % 12) as f32 * 30.0 + m as f32 * 0.5).to_radians(),
        (m as f32 * 6.0 + s as f32 * 0.1).to_radians(),
        (s as f32 * 6.0 / 360.0) * tau,
    )
}

fn polar(c: (f32, f32), r: f32, a: f32) -> (f32, f32) {
    (c.0 + r * a.sin(), c.1 - r * a.cos())
}

impl WidgetImpl for Analog {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let label = w.opt_str("label").unwrap_or("").trim();
        let ts = small(r);
        let label_h = if label.is_empty() { 0.0 } else { ts * 1.6 };
        let side = r.w.min(r.h - label_h).max(10.0);
        let c = (r.x + r.w / 2.0, r.y + (r.h - label_h) / 2.0);
        let rad = side / 2.0;
        let ms = now_ms();
        let t = match w.opt_str("zone").map(str::trim).filter(|z| !z.is_empty()) {
            Some(z) => zone_civil(ms, z).unwrap_or_else(|| local_civil(ms)),
            None => local_civil(ms),
        };
        let (fg, muted) = (cx.fg(), cx.muted());
        circle(c.0, c.1, rad, mix_card(cx));
        ring(c.0, c.1, rad - 1.0, 2.0, cx.track());
        for i in 0..60 {
            let a = (i as f32 * 6.0).to_radians();
            let big = i % 5 == 0;
            let p0 = polar(c, rad * if big { 0.84 } else { 0.91 }, a);
            let p1 = polar(c, rad * 0.96, a);
            line(p0.0, p0.1, p1.0, p1.1, if big { 2.2 } else { 1.0 }, if big { fg } else { muted });
        }
        if w.opt_bool("numbers", false) {
            for (i, n) in ["12", "3", "6", "9"].iter().enumerate() {
                let p = polar(c, rad * 0.66, i as f32 * std::f32::consts::FRAC_PI_2);
                centered(cx, n, p.0, p.1, rad * 0.2, rad * 0.4, Weight::Bold, fg);
            }
        }
        let (ha, ma, sa) = hand_angles(t.hour(), t.minute(), t.second());
        let hp = polar(c, rad * 0.5, ha);
        let mp = polar(c, rad * 0.75, ma);
        line(c.0, c.1, hp.0, hp.1, (rad * 0.07).max(3.0), fg);
        line(c.0, c.1, mp.0, mp.1, (rad * 0.05).max(2.0), fg);
        if w.opt_bool("seconds", true) {
            let acc = cx.accent();
            let tail = polar(c, -rad * 0.15, sa);
            let sp = polar(c, rad * 0.85, sa);
            line(tail.0, tail.1, sp.0, sp.1, (rad * 0.02).max(1.2), acc);
        }
        circle(c.0, c.1, (rad * 0.05).max(2.5), cx.accent());
        if !label.is_empty() {
            cx.fonts.draw_fit(
                label,
                r.x + r.w / 2.0,
                r.bottom() - ts * 0.2,
                ts * 1.1,
                r.w,
                0.5,
                Weight::Regular,
                muted,
            );
        }
    }
}

fn mix_card(cx: &DrawCtx) -> Color {
    color(mix(cx.pal.card(), cx.pal.bg, 0.4))
}

// ------------------------------------------------------------------ world clock

struct WorldClock;

impl WidgetImpl for WorldClock {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let lines: Vec<String> = w
            .options()
            .get("zones")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let zones: Vec<ZoneLine> = if lines.iter().any(|l| !l.trim().is_empty()) {
            lines.iter().filter_map(|l| parse_zone_line(l)).collect()
        } else {
            DEFAULT_ZONES.iter().filter_map(|l| parse_zone_line(l)).collect()
        };
        if zones.is_empty() {
            return;
        }
        let h12 = !w.opt_bool("hour24", true);
        let ms = now_ms();
        let local = local_civil(ms);
        let vertical = r.h > r.w * 1.1;
        let n = zones.len();
        for (i, z) in zones.iter().enumerate() {
            let cell = if vertical {
                let ch = r.h / n as f32;
                Rect::new(r.x, r.y + i as f32 * ch, r.w, ch)
            } else {
                let cw = r.w / n as f32;
                Rect::new(r.x + i as f32 * cw, r.y, cw, r.h)
            };
            let civil = zone_civil(ms, &z.zone);
            let (time, note) = match civil {
                Some(t) => (fmt_clock(t, h12), zone_day_note(local, t)),
                None => ("??".to_string(), "unknown zone".to_string()),
            };
            let note = if crate::core::i18n::lang() == "ru" {
                note.replace("Today", "Сегодня").replace("Tomorrow", "Завтра").replace("Yesterday", "Вчера").replace('h', " ч")
            } else {note};
            let pad = 4.0;
            let inner = cell.inset(pad);
            if i > 0 {
                if vertical {
                    line(cell.x + 6.0, cell.y, cell.right() - 6.0, cell.y, 1.0, cx.track());
                } else {
                    line(cell.x, cell.y + 6.0, cell.x, cell.bottom() - 6.0, 1.0, cx.track());
                }
            }
            if vertical && inner.w > 175.0 {
                // name left, time right, note under the name
                let nm = (inner.h * 0.3).clamp(10.0, 16.0);
                let big = (inner.h * 0.5).clamp(14.0, 34.0);
                let tw = cx.fonts.width(&time, big, Weight::Bold).min(inner.w * 0.5);
                cx.fonts.draw_fit(&z.name, inner.x, inner.y + inner.h * 0.45, nm * 1.1, inner.w - tw - 8.0, 0.0, Weight::Bold, cx.fg());
                cx.fonts.draw_fit(&note, inner.x, inner.y + inner.h * 0.8, nm * 0.85, inner.w - tw - 8.0, 0.0, Weight::Regular, cx.muted());
                cx.fonts.draw_fit(&time, inner.right(), inner.y + inner.h * 0.68, big, inner.w * 0.5, 1.0, Weight::Bold, cx.fg());
            } else {
                let nm = (inner.h * 0.2).clamp(9.0, 16.0);
                let big = (inner.h * 0.38).clamp(14.0, 44.0);
                let cxm = inner.x + inner.w / 2.0;
                cx.fonts.draw_fit(&z.name, cxm, inner.y + nm * 1.1, nm, inner.w, 0.5, Weight::Regular, cx.muted());
                let size = cx.fonts.fit_size(&time, big, inner.w, Weight::Bold);
                let tw = cx.fonts.width(&time, size, Weight::Bold);
                cx.fonts.draw(&time, cxm - tw / 2.0, inner.y + inner.h * 0.58 + size * 0.3, size, Weight::Bold, cx.fg());
                let ns = nm * 0.85;
                // "Today, -8h" becomes "-8h" in a narrow column
                let short = note.split_once(", ").map_or("", |(_, diff)| diff);
                let note = if cx.fonts.width(&note, ns.min(8.0), Weight::Regular) <= inner.w { &*note } else { short };
                cx.fonts.draw_fit(note, cxm, inner.bottom() - nm * 0.2, ns, inner.w, 0.5, Weight::Regular, cx.muted());
            }
        }
    }
}

// ------------------------------------------------------------------ word clock

struct WordClock;

impl WidgetImpl for WordClock {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, _w: &WidgetView) {
        let r = cx.inner(rect);
        let t = now_civil();
        let (lead, main) = if crate::core::i18n::is_ru() {
            time_in_russian(t.hour(), t.minute())
        } else {
            time_in_words(t.hour(), t.minute())
        };
        let sm = (r.h * 0.11).clamp(9.0, 16.0);
        cx.fonts.draw_fit(lead, r.x, r.y + sm, sm * 1.1, r.w, 0.0, Weight::Regular, cx.muted());
        let date = fmt_long_date(t.date());
        cx.fonts.draw_fit(&date, r.x, r.bottom(), sm, r.w, 0.0, Weight::Regular, cx.muted());
        // the words, wrapped; the last word (the hour) in the accent colour
        let area = Rect::new(r.x, r.y + sm * 1.6, r.w, (r.h - sm * 3.4).max(10.0));
        let text = main.join(" ");
        let mut size = (area.h * 0.5).clamp(14.0, 64.0);
        let lines = loop {
            let l = cx.fonts.wrap(&text, size, area.w, Weight::Bold);
            if (l.len() as f32 * size * 1.15 <= area.h || size <= 12.0) && l.iter().all(|s| cx.fonts.width(s, size, Weight::Bold) <= area.w + 0.5 || size <= 12.0) {
                break l;
            }
            size *= 0.9;
        };
        let lh = size * 1.15;
        let top = area.y + (area.h - lh * lines.len() as f32) / 2.0;
        let last = lines.len().saturating_sub(1);
        for (i, l) in lines.iter().enumerate() {
            let col = if i == last { cx.accent() } else { cx.fg() };
            cx.fonts.draw(l, r.x, top + lh * i as f32 + size * 0.85, size, Weight::Bold, col);
        }
        let _ = t.year();
    }
}
