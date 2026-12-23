//! `calendar`, `agenda`, `nextup`, `progress`, `countdown` and `prayer-times`.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Timelike};
use macroquad::prelude::Vec2;
use serde_json::Value;

use super::clockmath::*;
use super::prayer::{self, Key};
use super::ui::{centered, glyph, title, Glyph, Hits};
use crate::core::layout::Rect;
use crate::core::model::parse_hex_color;
use crate::ui::shapes::{circle, color, progress_bar, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("calendar", || Box::new(Calendar::default()));
    reg.register("agenda", || Box::new(Agenda));
    reg.register("nextup", || Box::new(NextUp));
    reg.register("progress", || Box::new(Progress));
    reg.register("countdown", || Box::new(Countdown));
    reg.register("prayer-times", || Box::new(Prayer));
}

// ------------------------------------------------------------------ events

/// One calendar event of the `calendar` feed.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub start: i64,
    pub end: i64,
    pub title: String,
    pub location: String,
    pub calendar: String,
    pub color: Option<[u8; 3]>,
    pub all_day: bool,
}

/// Parses the feed document (`{events:[...], updated, errors}`); `None` when it has no `events`.
pub fn parse_events(data: &Value) -> Option<Vec<Event>> {
    let list = data.get("events")?.as_array()?;
    let mut out: Vec<Event> = list
        .iter()
        .filter_map(|e| {
            Some(Event {
                start: e["start"].as_i64()?,
                end: e["end"].as_i64().or(e["start"].as_i64())?,
                title: e["title"].as_str().unwrap_or("").to_string(),
                location: e["location"].as_str().unwrap_or("").to_string(),
                calendar: e["calendar"].as_str().unwrap_or("").to_string(),
                color: e["color"].as_str().and_then(parse_hex_color),
                all_day: e["allDay"].as_bool().unwrap_or(false),
            })
        })
        .collect();
    out.sort_by_key(|e| e.start);
    Some(out)
}

/// `Work, Home` -> lower-case names; empty = every calendar.
pub fn calendar_filter(text: &str) -> Vec<String> {
    text.split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn visible(e: &Event, only: &[String]) -> bool {
    only.is_empty() || only.contains(&e.calendar.to_lowercase())
}

/// `Now` / `in 12 min` / `in 3h 05m` (empty when further than a day away).
pub fn in_text(start: i64, now: i64) -> String {
    let m = (start - now + 30_000).div_euclid(60_000);
    if m < 1 {
        "now".into()
    } else if m < 60 {
        format!("in {m} min")
    } else if m < 24 * 60 {
        format!("in {}", fmt_dur(start - now))
    } else {
        String::new()
    }
}

/// `Today` / `Tomorrow` / `Fri 18 Dec`.
pub fn day_name(ms: i64, now: i64) -> String {
    let (d, n) = (local_civil(ms).date(), local_civil(now).date());
    match (d - n).num_days() {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        _ => fmt_short_date(d),
    }
}

fn event_color(cx: &DrawCtx, e: &Event) -> macroquad::prelude::Color {
    color(e.color.unwrap_or(cx.pal.accent))
}

fn events_of(w: &WidgetView) -> (Option<Vec<Event>>, Vec<String>) {
    let ev = w.first_feed_data().and_then(parse_events);
    let only = calendar_filter(w.opt_str("calendars").unwrap_or(""));
    (ev, only)
}

fn feed_note(w: &WidgetView) -> &'static str {
    // without a source the feed never starts, so "Loading..." would stay forever
    if w.opt_str("source").unwrap_or("").trim().is_empty() {
        return "Add an ICS source in the widget options";
    }
    match w.first_feed() {
        None => "Loading...",
        Some(f) if !f.ok => "Calendar unavailable",
        _ => "Add an ICS source in the widget options",
    }
}

fn hm(ms: i64) -> String {
    fmt_clock(local_civil(ms), false)
}

// ------------------------------------------------------------------ calendar

#[derive(Default)]
struct Calendar {
    offset: i32,
    /// `w.time` after which the view returns to the current month.
    back_at: f64,
    hits: Hits,
}

const BROWSE_SECS: f64 = 60.0;

impl WidgetImpl for Calendar {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        if self.offset != 0 && w.time > self.back_at {
            self.offset = 0;
        }
        self.hits.clear();
        let r = cx.inner(rect);
        let now = local_civil(now_ms());
        let (y, m) = add_months(now.year(), now.month(), self.offset);
        let first = week_start(false);
        let ts = (r.h * 0.085).clamp(10.0, 16.0);
        // header: ‹ Month Year ›   Week N
        let head_h = ts * 1.9;
        let ru = crate::core::i18n::lang() == "ru";
        let months = ["Январь", "Февраль", "Март", "Апрель", "Май", "Июнь", "Июль", "Август", "Сентябрь", "Октябрь", "Ноябрь", "Декабрь"];
        let month = format!("{} {y}", if ru {months[m as usize - 1]} else {MONTHS[m as usize - 1]});
        let mcol = if self.offset != 0 { cx.accent() } else { cx.fg() };

        let ay = r.y + head_h / 2.0;
        glyph(Glyph::Prev, r.x + ts, ay, ts * 0.6, cx.muted());
        self.hits.add(Rect::new(r.x, r.y, r.w * 0.2, head_h), 0);
        self.hits.add(Rect::new(r.right() - r.w * 0.2, r.y, r.w * 0.2, head_h), 1);
        self.hits.add(Rect::new(r.x + r.w * 0.2, r.y, r.w * 0.6, head_h), 2);
        glyph(Glyph::Next, r.right() - ts, ay, ts * 0.6, cx.muted());
        let wk = week_number(NaiveDate::from_ymd_opt(y, m, now.day().min(days_in_month(y, m))).unwrap_or(now.date()), first);
        let week = if ru { format!("Н{wk}") } else {format!("W{wk}")};
        let ww = cx.fonts.width(&week, ts * 0.85, Weight::Regular);
        let space = (r.w - ts * 4.0).max(1.0);
        let show_week = space > cx.fonts.width(&month, ts, Weight::Bold) + ww + 12.0;
        let width = if show_week { space - ww - 10.0 } else {space};
        centered(cx, &month, r.x + ts * 2.0 + width/2.0, ay, ts * 1.14, width, Weight::Bold, mcol);
        if show_week {
            cx.fonts.draw(&week, r.right() - ts * 2.0 - ww, ay + ts * 0.29, ts * 0.85, Weight::Regular, cx.muted());
        }
        // weekday header
        let cells = month_grid(y, m, first, (self.offset == 0).then_some(now.date()));
        let rows = cells.len() / 7;
        let grid_top = r.y + head_h;
        let hdr_h = ts * 1.5;
        let cw = r.w / 7.0;
        let ch = ((r.bottom() - grid_top - hdr_h) / rows as f32).max(6.0);
        for i in 0..7 {
            let wd = (first.num_days_from_monday() as usize + i) % 7;
            let col = if wd >= 5 { cx.accent() } else { cx.muted() };
            centered(cx, if ru { ["Пн","Вт","Ср","Чт","Пт","Сб","Вс"][wd] } else {&WEEKDAYS[wd][..1]}, r.x + cw * (i as f32 + 0.5), grid_top + hdr_h / 2.0, ts * 0.9, cw, Weight::Regular, col);
        }
        let ds = (ch * 0.5).clamp(8.0, ts * 1.2);
        for (i, c) in cells.iter().enumerate() {
            let (cxm, cym) = (r.x + cw * ((i % 7) as f32 + 0.5), grid_top + hdr_h + ch * ((i / 7) as f32 + 0.5));
            let col = if c.out {
                cx.track()
            } else if c.weekend {
                cx.accent()
            } else {
                cx.fg()
            };
            if c.today {
                circle(cxm, cym, (ch * 0.5).min(cw * 0.5).min(ds * 1.0 + 3.0), cx.accent());
                centered(cx, &c.day.to_string(), cxm, cym, ds, cw, Weight::Bold, color(cx.pal.bg));
            } else {
                centered(cx, &c.day.to_string(), cxm, cym, ds, cw, Weight::Regular, col);
            }
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        let _ = (rect, cx.view.now);
        match self.hits.at(pos.x, pos.y)? {
            0 => self.offset -= 1,
            1 => self.offset += 1,
            _ => self.offset = 0,
        }
        self.back_at = cx.view.time + BROWSE_SECS;
        None
    }
}

// ------------------------------------------------------------------ agenda

struct Agenda;

impl WidgetImpl for Agenda {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let (events, only) = events_of(w);
        let now = now_ms();
        let days = w.opt_f64("days", 7.0).clamp(1.0, 14.0);
        let (show_loc, show_cd, show_end) = (
            w.opt_bool("location", true),
            w.opt_bool("showCountdown", true),
            w.opt_bool("showEndTime", true),
        );
        let ttl = w.opt_str("title").filter(|t| !t.is_empty()).unwrap_or("Agenda");
        let Some(events) = events else {
            title(cx, r, ttl);
            crate::ui::empty::draw(cx, Rect::new(r.x, r.y + 28.0, r.w, (r.h - 28.0).max(20.0)), feed_note(w));
            return;
        };
        let today = local_civil(now).date();
        let until = local_to_ms((today + Duration::days(days.floor() as i64)).and_hms_opt(0, 0, 0).unwrap_or_default()) + ((days - days.floor()) * 86_400_000.0) as i64;
        let list: Vec<&Event> = events
            .iter()
            .filter(|e| e.end > now && e.start < until && visible(e, &only))
            .collect();
        if w.opt_bool("autoHide", false) && list.is_empty() {
            return;
        }
        let timed: Vec<&&Event> = list.iter().filter(|e| !e.all_day).collect();
        let cur = timed.iter().find(|e| e.start <= now).map(|e| **e);
        let next = timed.iter().find(|e| e.start > now).map(|e| **e);
        let small_mode = rect.h < 110.0 || rect.w < 150.0;
        if small_mode {
            match cur.or(next).or(list.first().copied()) {
                None => {
                    cx.fonts.draw_fit("No events", r.x, r.y + r.h * 0.5, 18.0, r.w, 0.0, Weight::Bold, cx.fg());
                    cx.fonts.draw_fit(&format!("next {} days", days as i64), r.x, r.y + r.h * 0.5 + 18.0, 12.0, r.w, 0.0, Weight::Regular, cx.muted());
                }
                Some(e) => {
                    let is_cur = cur.is_some_and(|c| std::ptr::eq(c, e));
                    let sub = if is_cur {
                        if show_end { format!("Now · until {}", hm(e.end)) } else { format!("Now · {}", hm(e.start)) }
                    } else if e.all_day {
                        format!("{} · all day", day_name(e.start, now))
                    } else {
                        let d = day_name(e.start, now);
                        let when = if show_cd && d == "Today" { Some(in_text(e.start, now)).filter(|s| !s.is_empty()).unwrap_or(d) } else { d };
                        format!("{when} · {}", hm(e.start))
                    };
                    rounded_rect(Rect::new(r.x, r.y + 2.0, 3.0, r.h - 4.0), 1.5, event_color(cx, e));
                    cx.fonts.draw_fit(&sub, r.x + 10.0, r.y + r.h * 0.38, 12.0, r.w - 10.0, 0.0, Weight::Regular, cx.muted());
                    cx.fonts.draw_aligned(&e.title, r.x + 10.0, r.y + r.h * 0.78, r.w - 10.0, (r.h * 0.34).clamp(13.0, 24.0), Align::Left, Weight::Bold, cx.fg());
                }
            }
            return;
        }
        let (ty, ts) = title(cx, r, ttl);
        if let Some(Value::Array(errs)) = w.first_feed_data().map(|d| &d["errors"]).filter(|e| e.as_array().is_some_and(|a| !a.is_empty())) {
            let _ = errs;
            cx.fonts.draw_fit("!", r.right(), ty, ts, ts, 1.0, Weight::Bold, color([0xff, 0x5c, 0x5c]));
        }
        let fs = (r.h * 0.085).clamp(10.0, 15.0);
        let row_h = fs * 1.9;
        let mut y = ty + 6.0;
        if list.is_empty() {
            cx.fonts.draw_fit(&format!("Nothing in the next {} days", days as i64), r.x, y + row_h, fs * 1.1, r.w, 0.0, Weight::Regular, cx.muted());
            return;
        }
        let mut last_day = String::new();
        let time_w = fs * 3.6;
        for e in &list {
            let at = e.start.max(now);
            let dn = day_name(at, now);
            let need = row_h + if dn != last_day { fs * 1.6 } else { 0.0 };
            if y + need > r.bottom() + 1.0 {
                break;
            }
            if dn != last_day {
                cx.fonts.draw(&dn, r.x, y + fs * 1.2, fs * 0.95, Weight::Bold, cx.accent());
                y += fs * 1.6;
                last_day = dn;
            }
            let is_now = cur.is_some_and(|c| std::ptr::eq(c, *e));
            let base = y + row_h * 0.6;
            let dot = event_color(cx, e);
            if is_now {
                let p = ((now - e.start) as f32 / (e.end - e.start).max(1) as f32).clamp(0.0, 1.0);
                let bar = Rect::new(r.x, y + row_h - 3.0, r.w, 3.0);
                progress_bar(bar, p, cx.track(), dot);
            }
            circle(r.x + 4.0, base - fs * 0.3, 3.5, dot);
            let tcol = if is_now { cx.fg() } else { cx.muted() };
            let ttxt = if e.all_day { "all day".to_string() } else { hm(e.start) };
            cx.fonts.draw_aligned(&ttxt, r.x + 12.0, base, time_w, fs, Align::Left, Weight::Regular, tcol);
            let when = if is_now && show_end {
                format!("until {}", hm(e.end))
            } else if show_cd && next.is_some_and(|n| std::ptr::eq(n, *e)) {
                in_text(e.start, now)
            } else {
                String::new()
            };
            let when_w = if when.is_empty() { 0.0 } else { cx.fonts.width(&when, fs * 0.9, Weight::Regular) + 8.0 };
            let mut label = e.title.clone();
            if show_loc && !e.location.is_empty() {
                label.push_str(" · ");
                label.push_str(&e.location);
            }
            let tx = r.x + 12.0 + time_w + 4.0;
            cx.fonts.draw_aligned(&label, tx, base, r.right() - tx - when_w, fs, Align::Left, if is_now { Weight::Bold } else { Weight::Regular }, cx.fg());
            if when_w > 0.0 {
                cx.fonts.draw_aligned(&when, r.right() - when_w, base, when_w, fs * 0.9, Align::Right, Weight::Regular, cx.muted());
            }
            y += row_h;
        }
    }
}

// ------------------------------------------------------------------ next up

struct NextUp;

impl WidgetImpl for NextUp {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let (events, only) = events_of(w);
        let now = now_ms();
        let ttl = w.opt_str("title").filter(|t| !t.is_empty()).unwrap_or("Next up");
        let Some(events) = events else {
            title(cx, r, ttl);
            crate::ui::empty::draw(cx, Rect::new(r.x, r.y + 28.0, r.w, (r.h - 28.0).max(20.0)), feed_note(w));
            return;
        };
        let evs: Vec<&Event> = events
            .iter()
            .filter(|e| !e.all_day && e.end > now && visible(e, &only))
            .collect();
        let cur = evs.iter().find(|e| e.start <= now).copied();
        let next = evs.iter().find(|e| e.start > now).copied();
        let Some(ev) = cur.or(next) else {
            if w.opt_bool("autoHide", false) {
                return;
            }
            title(cx, r, ttl);
            cx.fonts.draw_fit("No events", r.x, r.y + r.h * 0.6, 22.0, r.w, 0.0, Weight::Bold, cx.fg());
            return;
        };
        let accent = event_color(cx, ev);
        let (ty, ts) = title(cx, r, ttl);
        rounded_rect(Rect::new(r.x, ty + ts * 0.6, 3.0, r.bottom() - ty - ts * 0.6), 1.5, accent);
        let x = r.x + 12.0;
        let tw = r.w - 12.0;
        let target = if cur.is_some() { ev.end } else { ev.start };
        let left_min = (target - now + 30_000).div_euclid(60_000);
        let dur = if left_min < 60 { format!("{} min", left_min.max(1)) } else { fmt_dur(target - now) };
        let same_day = local_civil(ev.start).date() == local_civil(now).date();
        let when = if cur.is_some() {
            format!("{dur} left")
        } else if same_day || left_min < 12 * 60 {
            format!("in {dur}")
        } else {
            WEEKDAYS[local_civil(ev.start).weekday().num_days_from_monday() as usize].to_string()
        };
        let big = (r.h * 0.2).clamp(14.0, 34.0);
        cx.fonts.draw_fit(&when, x, ty + big * 1.35, big, tw, 0.0, Weight::Bold, accent);
        let mut lines = cx.fonts.wrap(&ev.title, (r.h * 0.14).clamp(12.0, 22.0), tw, Weight::Bold);
        lines.truncate(2);
        let ls = (r.h * 0.14).clamp(12.0, 22.0);
        let mut y = ty + big * 1.35 + ls * 1.4;
        for l in &lines {
            cx.fonts.draw(l, x, y, ls, Weight::Bold, cx.fg());
            y += ls * 1.2;
        }
        let mut meta = format!("{}–{}", hm(ev.start), hm(ev.end));
        if !ev.location.is_empty() {
            meta.push_str(" · ");
            meta.push_str(&ev.location);
        }
        if let (Some(_), Some(n)) = (cur, next) {
            meta.push_str(&format!(" · then {} at {}", n.title, hm(n.start)));
        }
        let ms = (r.h * 0.09).clamp(9.0, 14.0);
        let bar_h = 5.0;
        let by = r.bottom() - bar_h;
        cx.fonts.draw_aligned(&meta, x, by - 6.0, tw, ms, Align::Left, Weight::Regular, cx.muted());
        if cur.is_some() {
            let p = ((now - ev.start) as f32 / (ev.end - ev.start).max(1) as f32).clamp(0.0, 1.0);
            progress_bar(Rect::new(x, by, tw, bar_h), p, cx.track(), accent);
        }
    }
}

// ------------------------------------------------------------------ progress

struct Progress;

impl WidgetImpl for Progress {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, _w: &WidgetView) {
        let r = cx.inner(rect);
        let now = local_civil(now_ms());
        let fr = progress_fractions(now, week_start(false));
        let ru = crate::core::i18n::lang() == "ru";
        let (ty, _) = title(cx, r, if ru {"Время"} else {"Time"});
        let names = if ru {["День", "Неделя", "Месяц", "Год"]} else {["Day", "Week", "Month", "Year"]};
        let top = ty + 8.0;
        let row_h = ((r.bottom() - top) / 4.0).max(14.0);
        let fs = (row_h * 0.34).clamp(9.0, 15.0);
        for (i, name) in names.iter().enumerate() {
            let y = top + row_h * i as f32;
            let pct = if i == 3 { format!("{:.1}%", fr[i] * 100.0) } else { format!("{:.0}%", fr[i] * 100.0) };
            cx.fonts.draw(name, r.x, y + fs * 1.1, fs, Weight::Regular, cx.muted());
            cx.fonts.draw_aligned(&pct, r.x, y + fs * 1.1, r.w, fs, Align::Right, Weight::Bold, cx.fg());
            let bh = (row_h * 0.16).clamp(4.0, 9.0);
            progress_bar(Rect::new(r.x, y + fs * 1.1 + 5.0, r.w, bh), fr[i] as f32, cx.track(), cx.accent());
        }
    }
}

// ------------------------------------------------------------------ countdown

struct Countdown;

impl WidgetImpl for Countdown {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let label = w.opt_str("label").filter(|s| !s.is_empty()).unwrap_or("Countdown");
        let ts = (r.h * 0.17).clamp(10.0, 16.0);
        cx.fonts.draw_fit(label, r.x, r.y + ts, ts, r.w, 0.0, Weight::Regular, cx.muted());
        let target = parse_target(w.opt_str("target").unwrap_or("2027-01-01 00:00"));
        let Some(t) = target else {
            cx.fonts.draw_fit("—", r.x, r.y + r.h * 0.7, 40.0, r.w, 0.0, Weight::Bold, cx.fg());
            cx.fonts.draw_fit("Use YYYY-MM-DD HH:MM", r.x, r.bottom(), ts * 0.9, r.w, 0.0, Weight::Regular, cx.muted());
            return;
        };
        let diff = local_to_ms(t) - now_ms();
        let text = fmt_countdown(diff);
        let col = if diff < 0 { cx.muted() } else { cx.fg() };
        let size = cx.fonts.fit_size(&text, (r.h * 0.5).clamp(16.0, 80.0), r.w, Weight::Bold);
        cx.fonts.draw(&text, r.x, r.y + r.h * 0.5 + size * 0.45, size, Weight::Bold, col);
        let sub = format!("{}, {}", fmt_short_date(t.date()), fmt_clock(t, false));
        cx.fonts.draw_fit(&sub, r.x, r.bottom(), ts * 0.9, r.w, 0.0, Weight::Regular, cx.muted());
    }
}

// ------------------------------------------------------------------ prayer times

struct Prayer;

/// Latitude/longitude from the options, else from the weather feed.
pub fn prayer_location(w: &WidgetView) -> Result<(f64, f64, String), &'static str> {
    let (lat_s, lon_s) = (w.opt_str("lat").unwrap_or("").trim(), w.opt_str("lon").unwrap_or("").trim());
    if !lat_s.is_empty() || !lon_s.is_empty() {
        return match (prayer::parse_coord(lat_s, -90.0, 90.0), prayer::parse_coord(lon_s, -180.0, 180.0)) {
            (Some(a), Some(b)) => Ok((a, b, format!("{a:.2}, {b:.2}"))),
            _ => Err("Invalid coordinates"),
        };
    }
    let d = w.first_feed_data().ok_or("Set a location or latitude/longitude")?;
    match (d["lat"].as_f64(), d["lon"].as_f64()) {
        (Some(a), Some(b)) => Ok((a, b, d["city"].as_str().unwrap_or("").to_string())),
        _ => Err("Set a location or latitude/longitude"),
    }
}

impl WidgetImpl for Prayer {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let (ty, ts) = title(cx, r, "Prayer times");
        let (lat, lon, label) = match prayer_location(w) {
            Ok(v) => v,
            Err(msg) => {
                cx.fonts.draw_fit(msg, r.x, r.y + r.h / 2.0 + 6.0, 13.0, r.w, 0.0, Weight::Regular, cx.muted());
                return;
            }
        };
        let title_w = cx.fonts.width("Prayer times", ts, Weight::Regular);
        if !label.is_empty() && r.w > title_w + 50.0 {
            let lw = r.w - title_w - 10.0;
            cx.fonts.draw_aligned(&label, r.right() - lw, ty, lw, ts, Align::Right, Weight::Regular, cx.muted());
        }
        let opts = prayer::Options {
            method: w.opt_str("method").unwrap_or("mwl").to_string(),
            hanafi: w.opt_str("asr") == Some("hanafi"),
            midnight_rule: w.opt_str("highLat") == Some("midnight"),
        };
        let ms = now_ms();
        let today = local_civil(ms).date();
        let next = prayer::next_prayer(today, ms, lat, lon, &opts);
        let keys: &[Key] = if w.opt_bool("sunrise", false) { &prayer::WITH_SUNRISE } else { &prayer::PRAYERS };
        // "next" line
        let big = (r.h * 0.16).clamp(13.0, 26.0);
        let y = ty + big * 1.5;
        let count = prayer::fmt_countdown(next.at - ms);
        let big = cx.fonts.fit_size(&format!("{}  {count}", next.key.name()), big, r.w, Weight::Bold);
        cx.fonts.draw(next.key.name(), r.x, y, big, Weight::Bold, cx.accent());
        cx.fonts.draw_aligned(&count, r.x, y, r.w, big, Align::Right, Weight::Bold, cx.fg());
        let mut top = y + 6.0;
        if next.today.estimated {
            let es = ts * 0.85;
            cx.fonts.draw("Estimated (polar day/night)", r.x, top + es, es, Weight::Regular, cx.muted());
            top += es * 1.4;
        }
        let row_h = ((r.bottom() - top) / keys.len() as f32).max(8.0);
        let fs = (row_h * 0.62).clamp(9.0, 15.0);
        for (i, k) in keys.iter().enumerate() {
            let ry = top + row_h * i as f32;
            let hot = !next.tomorrow && *k == next.key;
            if hot {
                rounded_rect(Rect::new(r.x - 3.0, ry, r.w + 6.0, row_h), 5.0, color(crate::core::model::mix(cx.pal.card(), cx.pal.accent, 0.25)));
            }
            let t: NaiveDateTime = local_civil(next.today.get(*k));
            let prefix = if next.today.estimated { "~" } else { "" };
            let col = if *k == Key::Sunrise { cx.muted() } else { cx.fg() };
            cx.fonts.draw(k.name(), r.x, ry + row_h * 0.5 + fs * 0.35, fs, if hot { Weight::Bold } else { Weight::Regular }, col);
            cx.fonts.draw_aligned(&format!("{prefix}{:02}:{:02}", t.hour(), t.minute()), r.x, ry + row_h * 0.5 + fs * 0.35, r.w, fs, Align::Right, if hot { Weight::Bold } else { Weight::Regular }, col);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn events_parse_sorted() {
        let d = json!({"updated": 1, "events": [
            {"start": 200, "end": 300, "title": "B", "calendar": "Work", "color": "#ff0000", "allDay": false},
            {"start": 100, "end": 150, "title": "A", "location": "Room 1", "calendar": "Home", "allDay": true},
            {"title": "broken"}
        ]});
        let ev = parse_events(&d).unwrap();
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].title, "A");
        assert!(ev[0].all_day);
        assert_eq!(ev[1].color, Some([255, 0, 0]));
        assert!(parse_events(&json!({"nope": 1})).is_none());
    }

    #[test]
    fn filters_and_texts() {
        let f = calendar_filter(" Work, home ,,");
        assert_eq!(f, vec!["work", "home"]);
        let mut e = Event { start: 0, end: 1, title: String::new(), location: String::new(), calendar: "Work".into(), color: None, all_day: false };
        assert!(visible(&e, &f));
        e.calendar = "Other".into();
        assert!(!visible(&e, &f));
        assert!(visible(&e, &[]));
        assert_eq!(in_text(1000, 0), "now");
        assert_eq!(in_text(12 * 60_000, 0), "in 12 min");
        assert_eq!(in_text(185 * 60_000, 0), "in 3h 05m");
        assert_eq!(in_text(30 * 3_600_000, 0), "");
    }

}
