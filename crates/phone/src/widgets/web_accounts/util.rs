//! Helpers shared by the web-accounts widgets.

use macroquad::prelude::Color;
use serde_json::Value;

use crate::core::layout::Rect;
use crate::ui::shapes::{color, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{DrawCtx, WidgetView};

pub const GOOD: [u8; 3] = [0x22, 0xc5, 0x5e];
pub const WARN: [u8; 3] = [0xf5, 0x9e, 0x0b];
pub const BAD: [u8; 3] = [0xef, 0x44, 0x44];

pub fn good() -> Color {
    color(GOOD)
}
pub fn warn() -> Color {
    color(WARN)
}
pub fn bad() -> Color {
    color(BAD)
}

/// What a widget shows instead of its content while its feed has nothing to draw.
pub enum Feed<'a> {
    Data(&'a Value),
    /// Message and whether it is an error (red) or a hint (muted).
    Message(String, bool),
}

/// The widget's first feed as data, or the message to show.
pub fn feed<'a>(w: &'a WidgetView, setup_hint: &str) -> Feed<'a> {
    if w.feed_ids().is_empty() {
        return Feed::Message(setup_hint.to_string(), false);
    }
    match w.first_feed() {
        None => Feed::Message("Waiting for data...".into(), false),
        Some(f) if !f.ok => Feed::Message(f.error.clone().unwrap_or_else(|| "Error".into()), true),
        Some(f) => Feed::Data(&f.data),
    }
}

/// Centred wrapped message in the card.
pub fn message(cx: &DrawCtx, rect: Rect, text: &str, is_error: bool) {
    let r = cx.inner(rect);
    let size = 13.0;
    let lines = cx.fonts.wrap(text, size, r.w, Weight::Regular);
    let lh = size + 4.0;
    let shown = lines.len().min(((r.h / lh) as usize).max(1));
    let top = r.y + (r.h - lh * shown as f32) / 2.0 + size;
    let col = if is_error { bad() } else { cx.muted() };
    for (i, l) in lines.iter().take(shown).enumerate() {
        cx.fonts.draw_aligned(l, r.x, top + lh * i as f32, r.w, size, Align::Center, Weight::Regular, col);
    }
}

/// Small bold title on the left and a muted note on the right; returns the height used.
pub fn title_row(cx: &DrawCtx, r: Rect, title: &str, note: &str) -> f32 {
    let size = 12.0;
    let tw = cx.fonts.width(title, size, Weight::Bold).min(r.w * 0.65);
    cx.fonts.draw_aligned(title, r.x, r.y + size, tw + 1.0, size, Align::Left, Weight::Bold, cx.muted());
    if !note.is_empty() {
        let x = r.x + tw + 8.0;
        cx.fonts.draw_aligned(note, x, r.y + size, (r.right() - x).max(0.0), size, Align::Right, Weight::Regular, cx.muted());
    }
    size + 8.0
}

/// A coloured pill with centred text; returns its width.
pub fn pill(cx: &DrawCtx, x: f32, y: f32, h: f32, text: &str, bg: Color, fg: Color) -> f32 {
    let size = (h * 0.62).max(9.0);
    let w = cx.fonts.width(text, size, Weight::Bold) + h * 0.8;
    rounded_rect(Rect::new(x, y, w, h), h / 2.0, bg);
    cx.fonts.draw_aligned(text, x, y + h / 2.0 + size * 0.36, w, size, Align::Center, Weight::Bold, fg);
    w
}

/// `90` -> `1m`, `7200` -> `2h`, `100000` -> `1d`.
pub fn age(secs: i64) -> String {
    let s = secs.max(0);
    match s {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", s / 60),
        3600..=86399 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86400),
    }
}

/// `5400` -> `1h 30m`, `300` -> `5m`, `45` -> `<1m`.
pub fn left(secs: f64) -> String {
    let m = (secs.max(0.0) / 60.0).round() as i64;
    match m {
        0 => "<1m".into(),
        1..=59 => format!("{m}m"),
        _ => format!("{}h {:02}m", m / 60, m % 60),
    }
}

/// Wall-clock `HH:MM` that is `secs` after the phone's current time.
pub fn clock_after(now: crate::core::model::ClockTime, secs: f64) -> String {
    let total = (now.hour * 3600 + now.minute * 60 + now.second) as i64 + secs as i64;
    let t = total.rem_euclid(86400);
    let day = if total >= 86400 { " +1d" } else { "" };
    format!("{:02}:{:02}{day}", t / 3600, t % 3600 / 60)
}

/// Days since 1970-01-01 of a civil date.
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(if m <= 2 { y - 1 } else { y });
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = i64::from((m + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Day number of an ISO date/time text (`2026-12-19T10:00:00.000Z`), by its date part.
pub fn iso_day(s: &str) -> Option<i64> {
    let d = s.get(..10)?;
    let (y, rest) = d.split_once('-')?;
    let (m, day) = rest.split_once('-')?;
    Some(days_from_civil(y.parse().ok()?, m.parse().ok()?, day.parse().ok()?))
}

pub fn today(now: crate::core::model::ClockTime) -> i64 {
    days_from_civil(now.year, now.month, now.day)
}

/// Case-insensitive membership in a comma separated filter (empty filter = everything).
pub fn in_filter(filter: &str, name: &str) -> bool {
    let names: Vec<&str> = filter.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    names.is_empty() || names.iter().any(|n| n.eq_ignore_ascii_case(name))
}

/// Taps recorded while drawing, resolved in `on_tap`.
#[derive(Default)]
pub struct Hits<T>(pub Vec<(Rect, T)>);

impl<T: Clone> Hits<T> {
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn add(&mut self, r: Rect, v: T) {
        self.0.push((r, v));
    }
    pub fn at(&self, x: f32, y: f32) -> Option<T> {
        self.0.iter().find(|(r, _)| r.contains(x, y)).map(|(_, v)| v.clone())
    }
}

/// Standard base64 decoding (padding optional, whitespace ignored); `None` on bad characters.
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

pub fn str_of<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::ClockTime;

    #[test]
    fn durations_and_ages() {
        assert_eq!((age(30), age(90), age(7300), age(200_000)), ("now".into(), "1m".into(), "2h".into(), "2d".into()));
        assert_eq!((left(30.0), left(300.0), left(5400.0)), ("<1m".into(), "5m".into(), "1h 30m".into()));
    }

    #[test]
    fn finish_time_wraps_past_midnight() {
        let t = ClockTime { year: 2026, month: 12, day: 18, weekday: 4, hour: 23, minute: 30, second: 0 };
        assert_eq!(clock_after(t, 3600.0), "00:30 +1d");
        assert_eq!(clock_after(t, 600.0), "23:40");
    }

    #[test]
    fn iso_days() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(iso_day("2026-12-19T10:00:00.000Z"), Some(days_from_civil(2026, 12, 19)));
        assert_eq!(iso_day("2026-12-19").unwrap() - iso_day("2026-12-18").unwrap(), 1);
        assert_eq!(iso_day("junk"), None);
    }

    #[test]
    fn base64() {
        assert_eq!(base64_decode("Zm9vYmFy").unwrap(), b"foobar");
        assert_eq!(base64_decode("Zg==").unwrap(), b"f");
        assert!(base64_decode("a$").is_none());
    }

    #[test]
    fn filters() {
        assert!(in_filter("", "Work"));
        assert!(in_filter("home, WORK", "work"));
        assert!(!in_filter("home", "work"));
    }
}
