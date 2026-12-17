//! Helpers shared by the widgets of this group.

use macroquad::prelude::Color;
use serde_json::Value;

use crate::core::layout::Rect;
use crate::ui::shapes::{color, sparkline};
use crate::ui::text::{Align, Weight};
use crate::widgets::{DrawCtx, WidgetView};

pub const UP_GREEN: [u8; 3] = [34, 197, 94];
pub const DOWN_RED: [u8; 3] = [239, 68, 68];
pub const AMBER: [u8; 3] = [245, 158, 11];

/// What the first feed of a widget currently holds.
pub enum Feed<'a> {
    /// The widget has no feed (an option is empty).
    None,
    Loading,
    Failed(&'a str),
    Data(&'a Value, i64),
}

pub fn feed_of<'a>(w: &'a WidgetView) -> Feed<'a> {
    if w.feed_ids().is_empty() {
        return Feed::None;
    }
    match w.first_feed() {
        None => Feed::Loading,
        // keep showing the last good data when a later sample failed
        Some(f) if !f.ok && f.data.is_null() => Feed::Failed(f.error.as_deref().unwrap_or("unavailable")),
        Some(f) => Feed::Data(&f.data, f.t),
    }
}

/// Centered two-line message (title + hint) for empty, loading and error states.
pub fn message(cx: &DrawCtx, rect: Rect, a: &str, b: &str) {
    let r = cx.inner(rect);
    let mid = r.y + r.h / 2.0;
    cx.fonts.draw_aligned(a, r.x, mid, r.w, 14.0, Align::Center, Weight::Bold, cx.fg());
    for (i, line) in cx.fonts.wrap(b, 12.0, r.w, Weight::Regular).iter().take(3).enumerate() {
        cx.fonts.draw_aligned(line, r.x, mid + 18.0 + 15.0 * i as f32, r.w, 12.0, Align::Center, Weight::Regular, cx.muted());
    }
}

/// Draw the standard message for a non-data feed state; `true` when it drew one.
pub fn draw_feed_state(cx: &DrawCtx, rect: Rect, name: &str, none_hint: &str, f: &Feed) -> bool {
    match f {
        Feed::None => message(cx, rect, name, none_hint),
        Feed::Loading => message(cx, rect, name, "Loading..."),
        Feed::Failed(e) => message(cx, rect, name, e),
        Feed::Data(..) => return false,
    }
    true
}

/// Price with a sensible number of decimals: `1,234.50`, `12.34`, `0.0123`.
pub fn fmt_price(x: f64) -> String {
    let a = x.abs();
    let s = if a >= 1000.0 {
        group(&format!("{x:.2}"))
    } else if a >= 1.0 {
        format!("{x:.2}")
    } else if a >= 0.01 {
        format!("{x:.4}")
    } else if a == 0.0 {
        "0".into()
    } else {
        format!("{x:.6}")
    };
    s
}

/// Insert thousands separators into the integer part of `1234567.89`.
fn group(s: &str) -> String {
    let (sign, rest) = s.strip_prefix('-').map_or(("", s), |r| ("-", r));
    let (int, frac) = rest.split_once('.').unwrap_or((rest, ""));
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if frac.is_empty() {
        format!("{sign}{out}")
    } else {
        format!("{sign}{out}.{frac}")
    }
}

pub fn fmt_pct(p: f64) -> String {
    format!("{}{:.2}%", if p > 0.0 { "+" } else { "" }, p)
}

/// `(rise, fall)` colours for the "red-up" / "green-up" convention.
pub fn rise_fall(colours: &str) -> (Color, Color) {
    let (g, r) = (color(UP_GREEN), color(DOWN_RED));
    if colours == "red-up" {
        (r, g)
    } else {
        (g, r)
    }
}

/// Colour of a change (`None`/0 = muted).
pub fn change_color(cx: &DrawCtx, change: Option<f64>, rf: (Color, Color)) -> Color {
    match change {
        Some(c) if c > 0.0 => rf.0,
        Some(c) if c < 0.0 => rf.1,
        _ => cx.muted(),
    }
}

/// Series of numbers from a JSON array.
pub fn series(v: &Value) -> Vec<f64> {
    v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default()
}

/// Line chart of `data` scaled to its own min/max inside `r`.
pub fn line_chart(r: Rect, data: &[f64], thickness: f32, col: Color) {
    if data.len() < 2 || r.w < 4.0 || r.h < 4.0 {
        return;
    }
    let (lo, hi) = data.iter().fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
    let span = (hi - lo).max(f64::EPSILON);
    let pts: Vec<f32> = data.iter().map(|v| ((v - lo) / span) as f32).collect();
    // a flat line sits in the middle instead of on the floor
    let pts = if hi - lo < 1e-12 { vec![0.5; data.len()] } else { pts };
    sparkline(Rect::new(r.x, r.y + 1.0, r.w, (r.h - 2.0).max(1.0)), &pts, pts.len(), thickness, col);
}

/// Age of an item sampled at `now_ms`: `5m`, `3h`, `2d`; empty when unknown or in the future.
pub fn age(now_ms: i64, t_ms: Option<i64>) -> String {
    let Some(t) = t_ms else { return String::new() };
    let s = (now_ms - t) / 1000;
    match s {
        i64::MIN..=-1 => String::new(),
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", s / 60),
        3600..=86399 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86400),
    }
}

/// Entries drawn by [`draw_entries`].
pub struct Entry {
    pub lead: String,
    pub text: String,
    pub meta: String,
}

/// Page state of a list widget: the first visible entry plus the hit boxes of the last frame.
#[derive(Default)]
pub struct Pager {
    pub offset: usize,
    pub shown: usize,
    pub hits: Vec<(f32, f32, usize)>,
}

impl Pager {
    /// A vertical swipe: `forward` = finger moved up (shows the next page).
    pub fn swipe(&mut self, forward: bool, total: usize) {
        let step = self.shown.max(1);
        self.offset = if forward {
            if self.offset + step < total { self.offset + step } else { 0 }
        } else {
            self.offset.saturating_sub(step)
        };
    }

    /// Index of the entry drawn at screen height `y`.
    pub fn hit(&self, y: f32) -> Option<usize> {
        self.hits.iter().find(|(a, b, _)| y >= *a && y < *b).map(|h| h.2)
    }
}

/// Draw `entries` from `pager.offset` down to the bottom of `r`: an optional lead (rank), the text
/// wrapped to `lines` lines and a muted meta line. Records hit boxes and the number shown.
pub fn draw_entries(cx: &DrawCtx, r: Rect, entries: &[Entry], lines: usize, pager: &mut Pager) {
    pager.hits.clear();
    pager.shown = 0;
    if pager.offset >= entries.len() {
        pager.offset = 0;
    }
    let (size, meta_size, gap) = (13.0_f32, 10.5_f32, 6.0_f32);
    let lead_w = entries.iter().map(|e| cx.fonts.width(&e.lead, meta_size, Weight::Bold)).fold(0.0, f32::max);
    let tx = r.x + if lead_w > 0.0 { lead_w + 6.0 } else { 0.0 };
    let tw = (r.right() - tx).max(10.0);
    let mut y = r.y;
    for (i, e) in entries.iter().enumerate().skip(pager.offset) {
        let mut wrapped = cx.fonts.wrap(&e.text, size, tw, Weight::Regular);
        wrapped.truncate(lines.max(1));
        let has_meta = !e.meta.is_empty();
        let h = wrapped.len() as f32 * (size + 3.0) + if has_meta { meta_size + 3.0 } else { 0.0 };
        if y + h > r.bottom() + 0.5 && pager.shown > 0 {
            break;
        }
        if y + h > r.bottom() + 0.5 && pager.shown == 0 && y + size > r.bottom() {
            break;
        }
        let top = y;
        if lead_w > 0.0 {
            cx.fonts.draw_aligned(&e.lead, r.x, y + size, lead_w, meta_size, Align::Right, Weight::Bold, cx.accent());
        }
        for (k, line) in wrapped.iter().enumerate() {
            // the last allowed line is ellipsised when the title is longer
            let last = k + 1 == wrapped.len();
            let shown: String = if last && cx.fonts.wrap(&e.text, size, tw, Weight::Regular).len() > wrapped.len() {
                cx.fonts.ellipsize(&format!("{line}  ..."), size, tw, Weight::Regular)
            } else {
                line.clone()
            };
            // one unbreakable word (CJK text has no spaces) is cut instead of running out of the card
            cx.fonts.draw_aligned(&shown, tx, y + size + k as f32 * (size + 3.0), tw, size, Align::Left, Weight::Regular, cx.fg());
        }
        y += wrapped.len() as f32 * (size + 3.0);
        if has_meta {
            cx.fonts.draw_aligned(&e.meta, tx, y + meta_size, tw, meta_size, Align::Left, Weight::Regular, cx.muted());
            y += meta_size + 3.0;
        }
        pager.hits.push((top, y + gap, i));
        pager.shown += 1;
        y += gap;
    }
    if entries.len() > pager.shown.max(1) {
        let txt = format!("{}-{} / {}", pager.offset + 1, pager.offset + pager.shown, entries.len());
        cx.fonts.draw_aligned(&txt, r.x, r.bottom() - 1.0, r.w, 9.5, Align::Right, Weight::Regular, cx.muted());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_formats() {
        assert_eq!(fmt_price(1234567.891), "1,234,567.89");
        assert_eq!(fmt_price(-1234.5), "-1,234.50");
        assert_eq!(fmt_price(12.345), "12.35");
        assert_eq!(fmt_price(0.5), "0.5000");
        assert_eq!(fmt_price(0.00001234), "0.000012");
        assert_eq!(fmt_price(0.0), "0");
        assert_eq!(fmt_pct(1.234), "+1.23%");
        assert_eq!(fmt_pct(-0.5), "-0.50%");
        assert_eq!(fmt_pct(0.0), "0.00%");
    }

    #[test]
    fn ages() {
        assert_eq!(age(10_000_000, Some(10_000_000 - 30_000)), "now");
        assert_eq!(age(10_000_000, Some(10_000_000 - 5 * 60_000)), "5m");
        assert_eq!(age(10_000_000, Some(10_000_000 - 3 * 3_600_000)), "3h");
        assert_eq!(age(10_000_000_000, Some(10_000_000_000 - 2 * 86_400_000)), "2d");
        assert_eq!(age(10, None), "");
        assert_eq!(age(10, Some(99_999_999)), "");
    }

    #[test]
    fn colour_convention() {
        let (up, down) = rise_fall("red-up");
        assert_eq!((up, down), (color(DOWN_RED), color(UP_GREEN)));
        assert_eq!(rise_fall("green-up").0, color(UP_GREEN));
        assert_eq!(rise_fall("anything").0, color(UP_GREEN));
    }

    #[test]
    fn pager_pages_and_wraps() {
        let mut p = Pager { shown: 4, ..Pager::default() };
        p.swipe(true, 10);
        assert_eq!(p.offset, 4);
        p.swipe(true, 10);
        assert_eq!(p.offset, 8);
        p.swipe(true, 10);
        assert_eq!(p.offset, 0, "wraps to the first page");
        p.offset = 8;
        p.swipe(false, 10);
        assert_eq!(p.offset, 4);
        p.hits = vec![(0.0, 20.0, 4), (20.0, 40.0, 5)];
        assert_eq!((p.hit(25.0), p.hit(50.0)), (Some(5), None));
    }

    #[test]
    fn series_reads_numbers_only() {
        assert_eq!(series(&serde_json::json!([1, "x", 2.5, null])), [1.0, 2.5]);
        assert!(series(&Value::Null).is_empty());
    }
}
