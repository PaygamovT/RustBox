//! `prayer-times`: the day as a ring (noon at the top) with the five prayers, the time that has
//! passed since the last one and the countdown to the next. When it is time to pray the whole
//! widget pulses until it is tapped. `style: list` shows only the times.

use chrono::{NaiveDate, NaiveDateTime, Timelike};
use macroquad::prelude::{Color, Vec2};
use rustbox_protocol::parse_place;

use super::clockmath::{local_civil, now_ms};
use super::prayer::{self, Key, Next, Options, PRAYERS, WITH_SUNRISE};
use super::ui::{centered, title};
use crate::core::i18n::is_ru;
use crate::core::layout::Rect;
use crate::core::model::{mix, Rgb};
use crate::ui::pace;
use crate::ui::shapes::{arc, circle, color, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{sound_of, Action, Bell, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("prayer-times", || Box::new(Prayer::default()));
}

const TEAL: Rgb = [45, 212, 191];
const AMBER: Rgb = [250, 199, 80];
/// Card colour at the height of a pulse.
const CALL: Rgb = [13, 118, 98];

#[derive(Default)]
struct Prayer {
    /// The prayer (its instant) whose call was tapped away.
    seen: Option<i64>,
}

/// Coordinates and name: latitude/longitude options, a place chosen in the editor, or the answer
/// of the weather feed for a plain city name.
pub fn location(w: &WidgetView) -> Result<(f64, f64, String), &'static str> {
    let ru = is_ru();
    let unset = if ru { "Выберите город в настройках виджета" } else { "Choose a location in this widget's options" };
    let opt = |key: &str| w.opt_str(key).unwrap_or("").trim();
    let (lat, lon) = (opt("lat"), opt("lon"));
    if !lat.is_empty() || !lon.is_empty() {
        return match (prayer::parse_coord(lat, -90.0, 90.0), prayer::parse_coord(lon, -180.0, 180.0)) {
            (Some(a), Some(b)) => Ok((a, b, format!("{a:.2}, {b:.2}"))),
            _ => Err(if ru { "Неверные координаты" } else { "Invalid coordinates" }),
        };
    }
    if let Some(p) = parse_place(opt("location")) {
        return Ok((p.lat, p.lon, p.short().to_string()));
    }
    let d = w.first_feed_data().ok_or(unset)?;
    match (d["lat"].as_f64(), d["lon"].as_f64()) {
        (Some(a), Some(b)) => Ok((a, b, d["city"].as_str().unwrap_or("").to_string())),
        _ => Err(unset),
    }
}

fn options(w: &WidgetView) -> Options {
    let adjust = w.opt_bool("adjust", false);
    let minutes = |key: &str| if adjust { w.opt_f64(key, 0.0).clamp(-60.0, 60.0) as i64 } else { 0 };
    Options {
        method: w.opt_str("method").unwrap_or("mwl").to_string(),
        hanafi: w.opt_str("asr") == Some("hanafi"),
        midnight_rule: w.opt_str("highLat") == Some("midnight"),
        adjust: [minutes("adjFajr"), minutes("adjDhuhr"), minutes("adjAsr"), minutes("adjMaghrib"), minutes("adjIsha")],
    }
}

/// The prayer that is being called right now, if the user wants to be told and has not tapped yet.
fn calling(w: &WidgetView, seen: Option<i64>, today: NaiveDate, now: i64, at: (f64, f64), o: &Options) -> Option<(Key, i64)> {
    if !w.opt_bool("blink", true) {
        return None;
    }
    let minutes = w.opt_f64("blinkMinutes", 20.0).clamp(1.0, 60.0) as i64;
    let (key, since) = prayer::last_prayer(today, now, at.0, at.1, o);
    (now - since < minutes * 60_000 && seen != Some(since)).then_some((key, since))
}

/// Angle of a time of day on the ring: noon at the top, clockwise.
fn angle(t: NaiveDateTime) -> f32 {
    let day = f64::from(t.num_seconds_from_midnight()) / 86_400.0;
    ((day - 0.75) * std::f64::consts::TAU) as f32
}

/// From `a` clockwise to `b`.
fn sweep(a: f32, b: f32) -> f32 {
    (b - a).rem_euclid(std::f32::consts::TAU)
}

/// "1:12" until the next prayer (rounded up, so it never says 0:00 before the time).
fn left(ms: i64) -> String {
    let m = (ms.max(0) + 59_999) / 60_000;
    format!("{}:{:02}", m / 60, m % 60)
}

fn hm(ms: i64) -> String {
    let t = local_civil(ms);
    format!("{:02}:{:02}", t.hour(), t.minute())
}

/// Space for the ring and for the texts beside or below it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Split {
    ring: Rect,
    list: Option<Rect>,
}

fn split(r: Rect) -> Split {
    let (gap, side) = (10.0, r.w.min(r.h));
    if r.w >= r.h * 1.5 && r.w - r.h - gap >= 60.0 {
        // beside the ring, but never so wide that names and times fall apart
        let w = (r.w - r.h - gap).min(r.h * 2.2);
        let x = r.x + (r.w - r.h - gap - w) / 2.0;
        Split { ring: Rect::new(x, r.y, r.h, r.h), list: Some(Rect::new(x + r.h + gap, r.y, w, r.h)) }
    } else if r.h - r.w >= 70.0 {
        Split { ring: Rect::new(r.x, r.y, r.w, r.w), list: Some(Rect::new(r.x, r.y + r.w + gap, r.w, r.h - r.w - gap)) }
    } else {
        Split { ring: Rect::new(r.x + (r.w - side) / 2.0, r.y + (r.h - side) / 2.0, side, side), list: None }
    }
}

struct Look<'a, 'b> {
    cx: &'a DrawCtx<'b>,
    ru: bool,
}

impl Look<'_, '_> {
    fn name(&self, k: Key) -> &'static str {
        k.name_in(self.ru)
    }

    fn ring(&self, area: Rect, next: &Next, last: i64, now: i64) {
        let cx = self.cx;
        let (mx, my) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
        let thick = (area.w * 0.075).clamp(4.0, 14.0);
        let radius = area.w / 2.0 - thick * 0.95;
        let on = |t: i64| {
            let a = angle(local_civil(t));
            (mx + radius * a.cos(), my + radius * a.sin())
        };
        arc(mx, my, radius, thick, 0.0, std::f32::consts::TAU, cx.track());
        // from the last prayer to the next one; the part behind us is lit
        let from = angle(local_civil(last));
        let (all, gone) = (sweep(from, angle(local_civil(next.at))), sweep(from, angle(local_civil(now))));
        arc(mx, my, radius, thick, from, from + all, color(mix(cx.pal.card(), TEAL, 0.32)));
        arc(mx, my, radius, thick, from, from + gone.min(all), color(TEAL));
        for k in PRAYERS {
            let (x, y) = on(next.today.get(k));
            if k == next.key {
                circle(x, y, thick * 0.95, color(cx.pal.card()));
                circle(x, y, thick * 0.72, color(AMBER));
            } else {
                circle(x, y, thick * 0.42, color(mix(cx.pal.card(), TEAL, if next.today.get(k) <= now { 0.95 } else { 0.7 })));
            }
        }
        let (x, y) = on(now);
        circle(x, y, thick * 0.62, color(cx.pal.card()));
        circle(x, y, thick * 0.4, cx.fg());
        let room = (radius - thick) * 1.7;
        let big = area.w * 0.23;
        centered(cx, self.name(next.key), mx, my - big * 0.68, area.w * 0.125, room * 0.9, Weight::Bold, color(AMBER));
        centered(cx, &left(next.at - now), mx, my + big * 0.28, big, room, Weight::Bold, cx.fg());
        if area.w >= 84.0 {
            let at = if self.ru { format!("в {}", hm(next.at)) } else { format!("at {}", hm(next.at)) };
            centered(cx, &at, mx, my + big * 1.08, area.w * 0.095, room * 0.8, Weight::Regular, cx.muted());
        }
    }

    fn list(&self, r: Rect, next: &Next, now: i64, sunrise: bool) {
        let cx = self.cx;
        let keys: &[Key] = if sunrise { &WITH_SUNRISE } else { &PRAYERS };
        let row = (r.h / keys.len() as f32).min(34.0);
        // one size for all rows: the widest name and its time must fit
        let widest = keys.iter().map(|k| cx.fonts.width(self.name(*k), 10.0, Weight::Bold)).fold(0.0, f32::max);
        let line = widest + cx.fonts.width("~00:00", 10.0, Weight::Bold) + 5.0;
        let size = (row * 0.64).min(10.0 * r.w / line).clamp(8.0, 19.0);
        let top = r.y + (r.h - row * keys.len() as f32) / 2.0;
        for (i, k) in keys.iter().enumerate() {
            let y = top + row * (i as f32 + 0.5) + size * 0.35;
            let hot = !next.tomorrow && *k == next.key;
            let (col, weight) = match () {
                () if hot => (color(AMBER), Weight::Bold),
                () if *k == Key::Sunrise || next.today.get(*k) <= now => (cx.muted(), Weight::Regular),
                () => (cx.fg(), Weight::Regular),
            };
            let time = format!("{}{}", if next.today.estimated { "~" } else { "" }, hm(next.today.get(*k)));
            let tw = cx.fonts.width(&time, size, weight);
            cx.fonts.draw_fit(self.name(*k), r.x, y, size, (r.w - tw - 5.0).max(10.0), 0.0, weight, col);
            cx.fonts.draw_aligned(&time, r.x, y, r.w, size, Align::Right, weight, col);
        }
    }

    /// The pulsing "time to pray" picture; a tap ends it.
    fn call(&self, rect: Rect, key: Key, at: i64, time: f64) {
        let cx = self.cx;
        pace::want(15.0);
        let pulse = 0.5 + 0.5 * ((time * 4.6).sin() as f32);
        let back = mix(cx.pal.card(), CALL, 0.25 + 0.75 * pulse);
        rounded_rect(rect, cx.radius, color(back));
        let r = cx.inner(rect);
        let white = Color::new(1.0, 1.0, 1.0, 1.0);
        let say = if self.ru { "Пора молиться" } else { "Time to pray" };
        let hints = if self.ru { ["Нажмите, чтобы остановить", "Нажмите"] } else { ["Tap to stop", "Tap"] };
        let s = split(r);
        let (mx, my) = (s.ring.x + s.ring.w / 2.0, s.ring.y + s.ring.h / 2.0);
        let thick = (s.ring.w * 0.075).clamp(4.0, 14.0);
        let radius = s.ring.w / 2.0 - thick * 0.95;
        arc(mx, my, radius, thick, 0.0, std::f32::consts::TAU, color(mix(back, TEAL, 0.55 + 0.45 * pulse)));
        let a = angle(local_civil(at));
        circle(mx + radius * a.cos(), my + radius * a.sin(), thick * 0.95, color(back));
        circle(mx + radius * a.cos(), my + radius * a.sin(), thick * 0.75, color(AMBER));
        let room = (radius - thick) * 1.75;
        match s.list {
            Some(l) => {
                centered(cx, self.name(key), mx, my, s.ring.w * 0.24, room, Weight::Bold, white);
                let size = (l.h * 0.2).clamp(11.0, 26.0);
                // readable, or the short one
                let long = cx.fonts.width(hints[0], 8.5, Weight::Regular) <= l.w;
                let hint = hints[usize::from(!long)];
                let lines = [(say, size, Weight::Bold, white), (&hm(at), size * 1.25, Weight::Bold, color(AMBER)), (hint, size * 0.62, Weight::Regular, white)];
                let total: f32 = lines.iter().map(|l| l.1 * 1.35).sum();
                let mut y = l.y + (l.h - total) / 2.0;
                for (text, size, weight, col) in lines {
                    y += size * 1.35;
                    cx.fonts.draw_fit(text, l.x, y - size * 0.3, size, l.w, 0.0, weight, col);
                }
            }
            None => {
                let big = s.ring.w * 0.22;
                centered(cx, say, mx, my - big * 0.95, s.ring.w * 0.1, room * 0.92, Weight::Regular, white);
                centered(cx, self.name(key), mx, my, big, room, Weight::Bold, white);
                centered(cx, &hm(at), mx, my + big * 0.98, s.ring.w * 0.15, room, Weight::Bold, color(AMBER));
            }
        }
    }
}

impl WidgetImpl for Prayer {
    fn bell(&mut self, w: &WidgetView) -> Option<Bell> {
        let (lat, lon, _) = location(w).ok()?;
        let now = now_ms();
        let (key, since) = calling(w, self.seen, local_civil(now).date(), now, (lat, lon), &options(w))?;
        let name = key.name_in(is_ru());
        let text = if is_ru() { format!("{name}: время молитвы") } else { format!("{name}: time to pray") };
        let sound = sound_of(w, false);
        Some(Bell { since, text, insist: false, vibrate: sound.is_some(), sound })
    }

    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let (lat, lon, city) = match location(w) {
            Ok(v) => v,
            Err(msg) => return crate::ui::empty::draw(cx, cx.inner(rect), msg),
        };
        let o = options(w);
        let now = now_ms();
        let today = local_civil(now).date();
        let look = Look { cx, ru: is_ru() };
        if let Some((key, at)) = calling(w, self.seen, today, now, (lat, lon), &o) {
            return look.call(rect, key, at, w.time);
        }
        let next = prayer::next_prayer(today, now, lat, lon, &o);
        let r = cx.inner(rect);
        let sunrise = w.opt_bool("sunrise", false);
        if w.opt_str("style") == Some("list") {
            let (y, ts) = title(cx, r, &format!("{} {}", look.name(next.key), left(next.at - now)));
            let used = cx.fonts.width(look.name(next.key), ts, Weight::Bold) + ts * 4.0;
            if r.w > used + 40.0 {
                cx.fonts.draw_aligned(&city, r.x + used, y, r.w - used, ts, Align::Right, Weight::Regular, cx.muted());
            }
            return look.list(Rect::new(r.x, y + 6.0, r.w, r.bottom() - y - 6.0), &next, now, sunrise);
        }
        let s = split(r);
        let (_, last) = prayer::last_prayer(today, now, lat, lon, &o);
        look.ring(s.ring, &next, last, now);
        if let Some(l) = s.list {
            look.list(l, &next, now, sunrise);
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, _pos: Vec2) -> Option<Action> {
        let (lat, lon, _) = location(cx.view).ok()?;
        let now = now_ms();
        let today = local_civil(now).date();
        if let Some((_, at)) = calling(cx.view, self.seen, today, now, (lat, lon), &options(cx.view)) {
            self.seen = Some(at);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::{ClockTime, Histories, Palette};
    use rustbox_protocol::{Theme, Widget};
    use serde_json::{json, Value};
    use std::collections::HashMap;

    const PLACE: &str = "Busan, South Korea@35.1,129.03";

    fn with_view<R>(opts: Value, f: impl FnOnce(&WidgetView) -> R) -> R {
        let widget = Widget { id: "p".into(), kind: "prayer-times".into(), options: opts.as_object().cloned().unwrap(), ..Widget::default() };
        let (theme, feeds, history) = (Theme::default(), HashMap::new(), Histories::default());
        f(&WidgetView {
            page: "home",
            widget: &widget,
            state: None,
            feeds: &feeds,
            data: None,
            theme: &theme,
            pal: Palette::from_theme(&theme),
            history: &history,
            now: ClockTime::now(),
            time: 0.0,
        })
    }

    #[test]
    fn a_chosen_place_needs_no_weather() {
        with_view(json!({ "location": PLACE }), |w| {
            assert_eq!(location(w).unwrap(), (35.1, 129.03, "Busan".to_string()));
        });
        with_view(json!({ "location": PLACE, "lat": "1", "lon": "2" }), |w| assert_eq!(location(w).unwrap().0, 1.0));
        with_view(json!({ "location": "Busan" }), |w| assert!(location(w).is_err(), "a plain name waits for the feed"));
        with_view(json!({ "lat": "91", "lon": "2" }), |w| assert!(location(w).is_err()));
    }

    #[test]
    fn it_calls_from_the_prayer_time_until_tapped_or_over() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
        let at = (35.1, 129.03);
        with_view(json!({ "location": PLACE, "blinkMinutes": 10 }), |w| {
            let o = options(w);
            let asr = prayer::compute(day, at.0, at.1, &o).asr;
            let call = |seen, now| calling(w, seen, day, now, at, &o);
            assert_eq!(call(None, asr - 1), None);
            assert_eq!(call(None, asr), Some((Key::Asr, asr)));
            assert_eq!(call(None, asr + 9 * 60_000), Some((Key::Asr, asr)));
            assert_eq!(call(None, asr + 10 * 60_000), None);
            assert_eq!(call(Some(asr), asr + 60_000), None, "tapped away");
            assert_eq!(call(Some(asr - 1), asr + 60_000), Some((Key::Asr, asr)), "that was another prayer");
        });
        with_view(json!({ "location": PLACE, "blink": false }), |w| {
            let o = options(w);
            let asr = prayer::compute(day, at.0, at.1, &o).asr;
            assert_eq!(calling(w, None, day, asr + 1, at, &o), None);
        });
    }

    #[test]
    fn corrections_apply_only_when_switched_on() {
        with_view(json!({ "adjFajr": 3 }), |w| assert_eq!(options(w).adjust, [0; 5]));
        with_view(json!({ "adjust": true, "adjFajr": 3, "adjIsha": -90 }), |w| assert_eq!(options(w).adjust, [3, 0, 0, 0, -60]));
    }

    #[test]
    fn noon_is_at_the_top_and_time_runs_clockwise() {
        let t = |h| angle(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap().and_hms_opt(h, 0, 0).unwrap());
        let top = -std::f32::consts::FRAC_PI_2;
        assert!((t(12) - top).abs() < 1e-5);
        assert!(t(18).abs() < 1e-5, "evening is on the right");
        assert!((sweep(t(18), t(6)) - std::f32::consts::PI).abs() < 1e-4, "the night goes round the bottom");
    }

    #[test]
    fn texts_round_up_to_the_minute() {
        assert_eq!(left(72 * 60_000), "1:12");
        assert_eq!(left(1), "0:01");
        assert_eq!(left(-5), "0:00");
    }

    #[test]
    fn the_ring_makes_room_for_the_list() {
        let phone = split(Rect::new(0.0, 0.0, 173.0, 88.0)); // 3x2 on the phone
        assert_eq!(phone.ring.w, 88.0);
        assert!(phone.list.unwrap().w >= 70.0);
        assert_eq!(split(Rect::new(0.0, 0.0, 110.0, 88.0)).list, None, "2x2: only the ring");
        let tall = split(Rect::new(0.0, 0.0, 100.0, 200.0));
        assert!(tall.list.unwrap().y > tall.ring.bottom());
        for r in [phone, tall] {
            let l = r.list.unwrap();
            assert!(l.right() <= 173.01 && l.bottom() <= 200.01);
        }
    }
}
