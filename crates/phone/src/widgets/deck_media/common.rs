//! Helpers shared by the Control Deck media widgets: feed access, buttons, icons, lists with
//! swipe scrolling, covers and the pure logic behind them (all testable without a GL context).

use macroquad::prelude::*;
use serde_json::Value;

use crate::core::layout::Rect;
use crate::ui::image::ImageFit;
use crate::ui::shapes::{circle, color, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{DrawCtx, SwipeDir, WidgetView};

pub const GOOD: [u8; 3] = [0x22, 0xc5, 0x5e];
pub const BAD: [u8; 3] = [0xef, 0x44, 0x44];

pub fn good() -> Color {
    color(GOOD)
}
pub fn bad() -> Color {
    color(BAD)
}

/// What a widget shows instead of its content while its feed has nothing to draw.
pub enum Feed<'a> {
    Data(&'a Value),
    Message(String, bool),
}

/// Data of the feed whose id starts with `prefix`, or the message to show (unsupported systems,
/// setup hints, errors).
pub fn feed<'a>(w: &'a WidgetView, prefix: &str, setup_hint: &str) -> Feed<'a> {
    let ids = w.feed_ids();
    let Some(id) = ids.iter().find(|i| i.starts_with(prefix)) else {
        return Feed::Message(setup_hint.to_string(), false);
    };
    match w.feed(id) {
        None => Feed::Message("Waiting for data...".into(), false),
        Some(f) if !f.ok => Feed::Message(f.error.clone().unwrap_or_else(|| "Error".into()), true),
        Some(f) if f.data["supported"] == false => Feed::Message("This needs Windows on the PC".into(), false),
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

pub fn str_of<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

/// Small bold heading (the `title` option or the widget's default label); returns the height used.
pub fn heading(cx: &DrawCtx, r: Rect, w: &WidgetView, default: &str, note: &str) -> f32 {
    let title = w.opt_str("title").map(str::trim).filter(|t| !t.is_empty()).unwrap_or(default);
    if w.opt_bool("hideTitle", false) {
        return 0.0;
    }
    let size = 12.0;
    let tw = cx.fonts.width(title, size, Weight::Bold).min(r.w * 0.65);
    cx.fonts.draw_aligned(title, r.x, r.y + size, tw + 1.0, size, Align::Left, Weight::Bold, cx.muted());
    if !note.is_empty() {
        let x = r.x + tw + 8.0;
        cx.fonts.draw_aligned(note, x, r.y + size, (r.right() - x).max(0.0), size, Align::Right, Weight::Regular, cx.muted());
    }
    size + 8.0
}

/// `65_000` -> `1:05`, `3_725_000` -> `1:02:05`.
pub fn fmt_ms(ms: i64) -> String {
    let s = (ms.max(0) / 1000) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Position `0..=1` of a tap at `x` on a bar spanning `start..start+len`.
pub fn bar_fraction(x: f32, start: f32, len: f32) -> f32 {
    if len <= 0.0 {
        0.0
    } else {
        ((x - start) / len).clamp(0.0, 1.0)
    }
}

/// Session a widget operates (mirrors the agent: pinned player, else the selected one, else the
/// current/first). `pinned` empty = follow the selection.
pub fn pick_session<'a>(d: &'a Value, pinned: &str) -> Option<&'a Value> {
    let list = d["sessions"].as_array()?;
    let same = |s: &Value, name: &str| {
        !name.is_empty() && (str_of(s, "id").eq_ignore_ascii_case(name) || str_of(s, "app").eq_ignore_ascii_case(name))
    };
    let pinned = pinned.trim();
    if !pinned.is_empty() {
        return list.iter().find(|s| same(s, pinned));
    }
    let sel = d["selected"].as_str().unwrap_or("");
    list.iter().find(|s| same(s, sel)).or_else(|| list.iter().find(|s| s["current"] == true)).or_else(|| list.first())
}

/// Name before `|` of an option line, or `fallback`.
pub fn line_name(line: &str, fallback: &str) -> String {
    match line.split_once('|') {
        Some((n, _)) if !n.trim().is_empty() => n.trim().to_string(),
        Some(_) => fallback.to_string(),
        None => {
            let t = line.trim();
            if t.is_empty() || t.starts_with("http") || t.starts_with("spotify:") {
                fallback.to_string()
            } else {
                t.to_string()
            }
        }
    }
}

/// Non-empty trimmed strings of a `list` option.
pub fn option_lines(w: &WidgetView, key: &str) -> Vec<String> {
    w.options()
        .get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect())
        .unwrap_or_default()
}

/// Taps recorded while drawing, resolved in `on_tap`.
pub struct Hits<T>(pub Vec<(Rect, T)>);

impl<T> Default for Hits<T> {
    fn default() -> Self {
        Hits(Vec::new())
    }
}

impl<T: Clone> Hits<T> {
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn add(&mut self, r: Rect, v: T) {
        self.0.push((r, v));
    }
    pub fn at(&self, x: f32, y: f32) -> Option<(Rect, T)> {
        self.0.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(r, v)| (*r, v.clone()))
    }
}

/// Vertical list position kept between frames and moved by swipes.
#[derive(Default)]
pub struct Scroll {
    pub first: usize,
}

impl Scroll {
    /// Keep `first` valid for `total` rows of which `visible` fit.
    pub fn clamp(&mut self, total: usize, visible: usize) {
        self.first = self.first.min(total.saturating_sub(visible.max(1)));
    }

    pub fn swipe(&mut self, dir: SwipeDir, visible: usize) {
        let step = (visible / 2).max(1);
        match dir {
            SwipeDir::Up => self.first += step,
            SwipeDir::Down => self.first = self.first.saturating_sub(step),
        }
    }
}

/// Opaque highlight colour: the accent mixed into the track colour (translucent rounded rects show
/// their corner circles twice).
pub fn tint(cx: &DrawCtx, amount: f32) -> Color {
    color(crate::core::model::mix(cx.pal.card(), cx.pal.accent, amount))
}

/// Dimmed text / icon colour of disabled controls.
pub fn dim(cx: &DrawCtx) -> Color {
    color(crate::core::model::mix(cx.pal.card(), cx.pal.fg, 0.35))
}

/// Rounded button with a text label (shrunk to fit).
pub fn button(cx: &DrawCtx, r: Rect, label: &str, on: bool, enabled: bool) {
    let fill = if on { cx.accent() } else { cx.track() };
    rounded_rect(r, (r.h * 0.25).min(10.0), if enabled { fill } else { color(crate::core::model::mix(cx.pal.card(), cx.pal.fg, 0.07)) });
    let col = if !enabled {
        dim(cx)
    } else if on {
        color([255, 255, 255])
    } else {
        cx.fg()
    };
    let size = (r.h * 0.38).clamp(10.0, 16.0);
    let size = cx.fonts.fit_size(label, size, r.w - 8.0, Weight::Bold);
    cx.fonts.draw_fit(label, r.x + r.w / 2.0, r.y + r.h / 2.0 + size * 0.35, size, r.w - 8.0, 0.5, Weight::Bold, col);
}

pub fn play_icon(cx: f32, cy: f32, s: f32, col: Color) {
    draw_triangle(vec2(cx - s * 0.35, cy - s * 0.5), vec2(cx - s * 0.35, cy + s * 0.5), vec2(cx + s * 0.55, cy), col);
}

pub fn pause_icon(cx: f32, cy: f32, s: f32, col: Color) {
    let w = s * 0.28;
    rounded_rect(Rect::new(cx - s * 0.4, cy - s * 0.5, w, s), 2.0, col);
    rounded_rect(Rect::new(cx + s * 0.4 - w, cy - s * 0.5, w, s), 2.0, col);
}

pub fn skip_icon(cx: f32, cy: f32, s: f32, next: bool, col: Color) {
    let d = if next { 1.0 } else { -1.0 };
    draw_triangle(
        vec2(cx - d * s * 0.45, cy - s * 0.45),
        vec2(cx - d * s * 0.45, cy + s * 0.45),
        vec2(cx + d * s * 0.3, cy),
        col,
    );
    rounded_rect(Rect::new(cx + d * s * 0.3 - if next { 0.0 } else { s * 0.12 }, cy - s * 0.45, s * 0.12, s * 0.9), 2.0, col);
}

/// Round transport button with an icon drawn by `icon`; returns the hit rect.
pub fn round_icon(cx: f32, cy: f32, rad: f32, fill: Color, enabled: bool, icon: impl Fn(f32, f32, f32, Color), fg: Color) -> Rect {
    circle(cx, cy, rad, fill);
    icon(cx, cy, rad * 0.9, if enabled { fg } else { Color::new(fg.r, fg.g, fg.b, 0.3) });
    Rect::new(cx - rad, cy - rad, rad * 2.0, rad * 2.0)
}

/// Heart outline/filled (favorites).
pub fn heart(cx: f32, cy: f32, s: f32, filled: bool, col: Color) {
    let r = s * 0.28;
    let (lx, rx, ty) = (cx - r, cx + r, cy - s * 0.12);
    if filled {
        circle(lx, ty, r, col);
        circle(rx, ty, r, col);
        draw_triangle(vec2(cx - r * 2.0 + 0.5, ty + r * 0.35), vec2(cx + r * 2.0 - 0.5, ty + r * 0.35), vec2(cx, cy + s * 0.5), col);
    } else {
        crate::ui::shapes::ring(lx, ty, r, 2.0, col);
        crate::ui::shapes::ring(rx, ty, r, 2.0, col);
        crate::ui::shapes::line(cx - r * 2.0 + 1.0, ty + r * 0.6, cx, cy + s * 0.5, 2.0, col);
        crate::ui::shapes::line(cx + r * 2.0 - 1.0, ty + r * 0.6, cx, cy + s * 0.5, 2.0, col);
    }
}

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

/// Draw the cover `key` of `covers` (a `{key: base64 jpeg}` object) into `r`; a plain tile when missing.
pub fn cover(cx: &mut DrawCtx, covers: &Value, ns: &str, key: &str, r: Rect) {
    rounded_rect(r, 5.0, cx.track());
    if key.is_empty() {
        return;
    }
    let ik = format!("dm:{ns}:{key}");
    if !cx.images.contains(&ik) {
        if let Some(bytes) = covers[key].as_str().and_then(base64_decode) {
            cx.images.insert_bytes(&ik, &bytes);
        }
    }
    cx.images.draw(&ik, r, ImageFit::Cover, WHITE);
}

/// Columns of a grid of `n` buttons at least `min_w` wide in a span of `w`.
pub fn grid_cols(n: usize, w: f32, min_w: f32) -> usize {
    ((w / min_w).floor() as usize).clamp(1, n.max(1))
}

/// One line of a track / playlist list.
pub struct Row<'a> {
    pub title: String,
    pub sub: String,
    pub right: String,
    /// `(covers object, namespace, key)`; `None` = no cover column.
    pub cover: Option<(&'a Value, &'static str, String)>,
    pub current: bool,
}

/// Height of a row (taller when it has a cover).
pub fn row_height(covers: bool) -> f32 {
    if covers {
        42.0
    } else {
        32.0
    }
}

pub fn draw_row(cx: &mut DrawCtx, r: Rect, row: &Row) {
    rounded_rect(r, 7.0, if row.current { tint(cx, 0.3) } else { cx.track() });
    let mut x = r.x + 6.0;
    if let Some((covers, ns, key)) = &row.cover {
        let c = Rect::new(r.x + 4.0, r.y + 4.0, r.h - 8.0, r.h - 8.0);
        cover(cx, covers, ns, key, c);
        x = c.right() + 8.0;
    }
    let right_w = if row.right.is_empty() { 0.0 } else { cx.fonts.width(&row.right, 11.0, Weight::Regular) + 8.0 };
    let tw = (r.right() - x - right_w - 6.0).max(10.0);
    let two = !row.sub.is_empty() && r.h >= 36.0;
    let title_y = if two { r.y + r.h / 2.0 - 2.0 } else { r.y + r.h / 2.0 + 4.5 };
    let col = if row.current { cx.accent() } else { cx.fg() };
    cx.fonts.draw_aligned(&row.title, x, title_y, tw, 13.0, Align::Left, Weight::Bold, col);
    if two {
        cx.fonts.draw_aligned(&row.sub, x, r.y + r.h / 2.0 + 12.0, tw, 11.0, Align::Left, Weight::Regular, cx.muted());
    }
    if right_w > 0.0 {
        cx.fonts.draw_aligned(&row.right, r.right() - right_w - 2.0, r.y + r.h / 2.0 + 4.0, right_w, 11.0, Align::Right, Weight::Regular, cx.muted());
    }
}

/// Draw rows (one per item, built by `make`) from `scroll.first`, record hits with their tag and
/// return how many fit. When not everything fits, a "n-m of total" footer takes the last line.
pub fn draw_list<'a, T: Clone>(
    cx: &mut DrawCtx,
    area: Rect,
    scroll: &mut Scroll,
    hits: &mut Hits<T>,
    covers: bool,
    n: usize,
    mut make: impl FnMut(usize) -> (Row<'a>, T),
) -> usize {
    let rh = row_height(covers);
    let fits = |h: f32| ((h + 3.0) / (rh + 3.0)) as usize;
    let full = fits(area.h).max(1);
    let footer = n > full;
    let visible = if footer { fits(area.h - 14.0).max(1) } else { full };
    scroll.clamp(n, visible);
    for (slot, i) in (scroll.first..n).take(visible).enumerate() {
        let rr = Rect::new(area.x, area.y + slot as f32 * (rh + 3.0), area.w, rh);
        let (row, tag) = make(i);
        draw_row(cx, rr, &row);
        hits.add(rr, tag);
    }
    if footer {
        let note = format!("{}-{} of {n}  (swipe up/down)", scroll.first + 1, (scroll.first + visible).min(n));
        cx.fonts.draw_aligned(&note, area.x, area.bottom() - 2.0, area.w, 10.0, Align::Right, Weight::Regular, cx.muted());
    }
    visible
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn time_format() {
        assert_eq!(fmt_ms(65_000), "1:05");
        assert_eq!(fmt_ms(0), "0:00");
        assert_eq!(fmt_ms(-5), "0:00");
        assert_eq!(fmt_ms(3_725_000), "1:02:05");
    }

    #[test]
    fn bar_taps() {
        assert_eq!(bar_fraction(50.0, 0.0, 100.0), 0.5);
        assert_eq!(bar_fraction(-10.0, 0.0, 100.0), 0.0);
        assert_eq!(bar_fraction(500.0, 0.0, 100.0), 1.0);
        assert_eq!(bar_fraction(5.0, 0.0, 0.0), 0.0);
    }

    #[test]
    fn session_pick_mirrors_the_agent() {
        let d = json!({ "selected": "b.exe", "sessions": [
            { "id": "a.exe", "app": "A", "current": true }, { "id": "b.exe", "app": "B" } ] });
        assert_eq!(str_of(pick_session(&d, "").unwrap(), "id"), "b.exe");
        assert_eq!(str_of(pick_session(&d, "a").unwrap(), "id"), "a.exe");
        assert!(pick_session(&d, "zzz").is_none(), "a missing pinned player is not replaced");
        let d = json!({ "selected": null, "sessions": [{ "id": "x", "app": "X" }, { "id": "y", "app": "Y", "current": true }] });
        assert_eq!(str_of(pick_session(&d, "").unwrap(), "id"), "y");
        assert!(pick_session(&json!({ "sessions": [] }), "").is_none());
    }

    #[test]
    fn line_names() {
        assert_eq!(line_name("Jazz|http://x", "Station 1"), "Jazz");
        assert_eq!(line_name("|http://x", "Station 1"), "Station 1");
        assert_eq!(line_name("http://x", "Station 1"), "Station 1");
        assert_eq!(line_name("Rock", "S"), "Rock");
    }

    #[test]
    fn scroll_clamps_and_steps() {
        let mut s = Scroll::default();
        s.swipe(SwipeDir::Up, 4);
        assert_eq!(s.first, 2);
        s.clamp(5, 4);
        assert_eq!(s.first, 1);
        s.swipe(SwipeDir::Down, 4);
        s.swipe(SwipeDir::Down, 4);
        assert_eq!(s.first, 0);
        s.clamp(0, 4);
        assert_eq!(s.first, 0);
    }

    #[test]
    fn grid_columns() {
        assert_eq!(grid_cols(10, 300.0, 100.0), 3);
        assert_eq!(grid_cols(2, 300.0, 100.0), 2);
        assert_eq!(grid_cols(0, 300.0, 100.0), 1);
        assert_eq!(grid_cols(5, 50.0, 100.0), 1);
    }

    #[test]
    fn base64() {
        assert_eq!(base64_decode("Zm9vYmFy").unwrap(), b"foobar");
        assert!(base64_decode("a$").is_none());
    }

    #[test]
    fn hits_prefer_the_last_added() {
        let mut h: Hits<u8> = Hits::default();
        h.add(Rect::new(0.0, 0.0, 10.0, 10.0), 1);
        h.add(Rect::new(0.0, 0.0, 5.0, 5.0), 2);
        assert_eq!(h.at(2.0, 2.0).unwrap().1, 2);
        assert_eq!(h.at(8.0, 8.0).unwrap().1, 1);
        assert!(h.at(20.0, 20.0).is_none());
    }
}
