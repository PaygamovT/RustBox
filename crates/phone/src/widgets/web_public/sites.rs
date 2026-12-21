//! `websites` (uptime list), `html` (HTML as formatted text) and `image` (picture from a URL).

use macroquad::prelude::{Vec2, WHITE};
use serde_json::Value;

use super::util::{draw_feed_state, feed_of, message, Feed, Pager, AMBER, DOWN_RED, UP_GREEN};
use crate::core::layout::Rect;
use crate::ui::image::ImageFit;
use crate::ui::shapes::{circle, color, rounded_rect, with_alpha};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, SwipeDir, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("websites", || Box::new(Websites::default()));
    reg.register("html", || Box::new(Html::default()));
    reg.register("image", || Box::new(Image::default()));
}

// ---------------------------------------------------------------- websites

#[derive(Debug, PartialEq)]
pub struct Site {
    pub name: String,
    pub up: bool,
    pub status: Option<i64>,
    pub ms: Option<i64>,
    pub error: Option<String>,
}

pub fn sites(d: &Value) -> Vec<Site> {
    d["sites"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|s| Site {
                    name: s["name"].as_str().unwrap_or("?").to_string(),
                    up: s["up"].as_bool().unwrap_or(false),
                    status: s["status"].as_i64(),
                    ms: s["ms"].as_i64(),
                    error: s["error"].as_str().map(String::from),
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Default)]
struct Websites {
    pager: Pager,
}

impl WidgetImpl for Websites {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let f = feed_of(w);
        if draw_feed_state(cx, rect, "Website status", "Add sites in the widget options", &f) {
            return;
        }
        let Feed::Data(d, _) = f else { return };
        let list = sites(d);
        let r = cx.inner(rect);
        let up = list.iter().filter(|s| s.up).count();
        if w.opt_bool("autoHide", false) && up == list.len() {
            cx.fonts.draw_aligned("All sites up", r.x, r.y + r.h / 2.0, r.w, 12.0, Align::Center, Weight::Regular, with_alpha([128, 128, 128], 0.6));
            return;
        }
        cx.fonts.draw_aligned("Website status", r.x, r.y + 11.0, r.w, 12.0, Align::Left, Weight::Bold, cx.muted());
        let sum = format!("{up}/{} up", list.len());
        let sum_col = if up == list.len() { color(UP_GREEN) } else { color(DOWN_RED) };
        cx.fonts.draw_aligned(&sum, r.x, r.y + 11.0, r.w, 11.0, Align::Right, Weight::Bold, sum_col);
        let body = Rect::new(r.x, r.y + 20.0, r.w, r.h - 20.0);
        let times = w.opt_bool("times", true);
        let fit = ((body.h / 22.0).floor() as usize).max(1);
        if self.pager.offset >= list.len() {
            self.pager.offset = 0;
        }
        let vis: Vec<&Site> = list.iter().skip(self.pager.offset).take(fit).collect();
        self.pager.shown = vis.len();
        let rh = (body.h / vis.len().max(1) as f32).min(30.0);
        for (i, s) in vis.iter().enumerate() {
            let mid = body.y + i as f32 * rh + rh / 2.0;
            let col = if s.up { color(UP_GREEN) } else { color(DOWN_RED) };
            circle(body.x + 5.0, mid, 4.5, col);
            let right = if s.up {
                let code = s.status.map(|c| c.to_string()).unwrap_or_default();
                match (times, s.ms) {
                    (true, Some(ms)) => format!("{code}  {ms} ms"),
                    _ => code,
                }
            } else {
                s.error.clone().or_else(|| s.status.map(|c| format!("HTTP {c}"))).unwrap_or_else(|| "down".into())
            };
            let rw = cx.fonts.width(&right, 11.0, Weight::Regular).min(body.w * 0.5);
            let rcol = if s.up && s.ms.is_some_and(|m| m > 1500) { color(AMBER) } else { cx.muted() };
            cx.fonts.draw_aligned(&right, body.right() - rw, mid + 4.0, rw, 11.0, Align::Right, Weight::Regular, rcol);
            cx.fonts.draw_aligned(&s.name, body.x + 16.0, mid + 5.0, body.w - rw - 26.0, 13.0, Align::Left, Weight::Bold, cx.fg());
        }
        if list.len() > self.pager.shown {
            let t = format!("{}-{} / {}", self.pager.offset + 1, self.pager.offset + self.pager.shown, list.len());
            cx.fonts.draw_aligned(&t, r.x, r.bottom() - 1.0, r.w, 9.5, Align::Right, Weight::Regular, cx.muted());
        }
    }
    fn on_tap(&mut self, _: &mut TapCtx, _: Rect, _: Vec2) -> Option<Action> {
        Some(Action::new("web.refresh"))
    }
    fn on_swipe(&mut self, cx: &mut TapCtx, _: Rect, _: Vec2, dir: SwipeDir) -> Option<Action> {
        let total = cx.view.first_feed_data().map_or(0, |d| sites(d).len());
        self.pager.swipe(dir == SwipeDir::Up, total);
        None
    }
}

// ---------------------------------------------------------------- html

/// One line of formatted text: `level` 1-3 = headings (bigger), 0 = body.
#[derive(Debug, PartialEq, Clone)]
pub struct Line {
    pub text: String,
    pub level: u8,
}

fn entity(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let hit = tail.find(';').filter(|e| *e <= 8).and_then(|e| {
            let name = &tail[1..e];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => name
                    .strip_prefix("#x")
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            };
            c.map(|c| (c, e))
        });
        match hit {
            Some((c, e)) => {
                out.push(c);
                rest = &tail[e + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// HTML to lines of text: scripts, styles, comments and unknown tags vanish, headings, paragraphs,
/// list items, line breaks and table rows start new lines.
pub fn html_lines(html: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut cur = String::new();
    let mut level = 0u8;
    let mut skip: Option<String> = None;
    let mut cur_level = 0u8;
    let flush = |cur: &mut String, level: u8, lines: &mut Vec<Line>| {
        let t = cur.split_whitespace().collect::<Vec<_>>().join(" ");
        if !t.is_empty() {
            lines.push(Line { text: t, level });
        }
        cur.clear();
    };
    let mut rest = html;
    while !rest.is_empty() {
        if let Some(name) = skip.clone() {
            // inside <script>/<style>: jump to the matching close tag, whatever the content holds
            let close = format!("</{name}");
            match rest.to_ascii_lowercase().find(&close) {
                Some(i) => {
                    rest = rest[i..].find('>').map_or("", |g| &rest[i + g + 1..]);
                    skip = None;
                }
                None => rest = "",
            }
            continue;
        }
        if let Some(i) = rest.find('<') {
            let text = &rest[..i];
            if skip.is_none() {
                cur.push_str(&entity(text));
            }
            rest = &rest[i..];
            if let Some(r) = rest.strip_prefix("<!--") {
                rest = r.find("-->").map_or("", |e| &r[e + 3..]);
                continue;
            }
            let Some(end) = rest.find('>') else { break };
            let tag = rest[1..end].trim();
            rest = &rest[end + 1..];
            let (closing, name) = match tag.strip_prefix('/') {
                Some(t) => (true, t),
                None => (false, tag),
            };
            let name = name.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
            if let Some(s) = &skip {
                if closing && *s == name {
                    skip = None;
                }
                continue;
            }
            match name.as_str() {
                "script" | "style" | "head" | "title" | "svg" | "noscript" if !closing => skip = Some(name),
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    flush(&mut cur, cur_level, &mut lines);
                    level = if closing { 0 } else { (name.as_bytes()[1] - b'0').clamp(1, 3) };
                    cur_level = level;
                }
                "p" | "div" | "br" | "tr" | "ul" | "ol" | "section" | "article" | "table" | "hr" | "blockquote" | "pre" => {
                    flush(&mut cur, cur_level, &mut lines);
                    cur_level = level;
                }
                "li" => {
                    flush(&mut cur, cur_level, &mut lines);
                    cur_level = level;
                    if !closing {
                        cur.push_str("- ");
                    }
                }
                "td" | "th" if !closing => cur.push_str("  "),
                _ => {}
            }
        } else {
            if skip.is_none() {
                cur.push_str(&entity(rest));
            }
            break;
        }
    }
    flush(&mut cur, cur_level, &mut lines);
    lines
}

#[derive(Default)]
struct Html {
    /// Scroll position in lines.
    scroll: usize,
    total: usize,
}

impl WidgetImpl for Html {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        if w.opt_bool("transparent", false) {
            // the host already painted the card: cover it with the page background
            rounded_rect(rect, cx.radius, color(cx.pal.bg));
        }
        let url = w.opt_str("url").unwrap_or("").trim();
        let src: String = if url.is_empty() {
            w.opt_str("html").unwrap_or("").to_string()
        } else {
            let f = feed_of(w);
            if draw_feed_state(cx, rect, "Custom HTML", "", &f) {
                return;
            }
            let Feed::Data(d, _) = f else { return };
            d["html"].as_str().unwrap_or("").to_string()
        };
        let lines = html_lines(&src);
        if lines.is_empty() {
            return message(cx, rect, "Custom HTML", "Nothing to show: write some HTML or an address in the widget options");
        }
        let r = cx.inner(rect);
        let mut rows: Vec<(String, u8)> = Vec::new();
        for l in &lines {
            let size = line_size(l.level);
            let weight = if l.level > 0 { Weight::Bold } else { Weight::Regular };
            for part in cx.fonts.wrap(&l.text, size, r.w, weight) {
                rows.push((part, l.level));
            }
        }
        self.total = rows.len();
        if self.scroll >= rows.len() {
            self.scroll = 0;
        }
        let mut y = r.y;
        for (text, level) in rows.iter().skip(self.scroll) {
            let size = line_size(*level);
            if y + size > r.bottom() + 2.0 {
                break;
            }
            let (weight, col) = if *level > 0 { (Weight::Bold, cx.fg()) } else { (Weight::Regular, cx.fg()) };
            cx.fonts.draw(text, r.x, y + size, size, weight, col);
            y += size + 4.0;
        }
    }
    /// A tap opens the page in the full-page text panel; a long press reloads it.
    fn on_tap(&mut self, cx: &mut TapCtx, _: Rect, _: Vec2) -> Option<Action> {
        let w = cx.view.widget;
        let url = w.options.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
        let html = if url.is_empty() {
            w.options.get("html").and_then(|v| v.as_str()).unwrap_or("").to_string()
        } else {
            cx.view.first_feed_data().and_then(|d| d["html"].as_str()).unwrap_or("").to_string()
        };
        if html.trim().is_empty() {
            return Some(Action::new("web.refresh"));
        }
        let title = if url.is_empty() { "Custom HTML" } else { url };
        cx.open_panel(title, html);
        None
    }
    fn on_long_press(&mut self, _: &mut TapCtx, _: Rect, _: Vec2) -> Option<Action> {
        Some(Action::new("web.refresh"))
    }
    fn on_swipe(&mut self, _: &mut TapCtx, _: Rect, _: Vec2, dir: SwipeDir) -> Option<Action> {
        let step = 3;
        self.scroll = if dir == SwipeDir::Up {
            if self.scroll + step < self.total { self.scroll + step } else { 0 }
        } else {
            self.scroll.saturating_sub(step)
        };
        None
    }
}

fn line_size(level: u8) -> f32 {
    match level {
        1 => 22.0,
        2 => 18.0,
        3 => 15.0,
        _ => 13.0,
    }
}

// ---------------------------------------------------------------- image

#[derive(Default)]
struct Image {
    key: String,
}

impl WidgetImpl for Image {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let f = feed_of(w);
        if draw_feed_state(cx, rect, "Image", "Set an image address in the widget options", &f) {
            return;
        }
        let Feed::Data(d, _) = f else { return };
        let key = format!("web-img:{}:{}", w.widget.id, d["key"].as_str().unwrap_or(""));
        if key != self.key {
            self.key = key.clone();
            if !cx.images.contains(&key) {
                let bytes = d["jpeg"].as_str().and_then(base64_decode).unwrap_or_default();
                cx.images.insert_bytes(&key, &bytes);
            }
        }
        let fit = if w.opt_str("fit") == Some("contain") { ImageFit::Contain } else { ImageFit::Cover };
        if !cx.images.draw(&key, rect, fit, WHITE) {
            return message(cx, rect, "Image", "The picture could not be shown");
        }
        let caption = w.opt_str("caption").unwrap_or("");
        if !caption.is_empty() {
            let bar = Rect::new(rect.x, rect.bottom() - 24.0, rect.w, 24.0);
            macroquad::prelude::draw_rectangle(bar.x, bar.y, bar.w, bar.h, with_alpha([0, 0, 0], 0.55));
            cx.fonts.draw_aligned(caption, bar.x + 8.0, bar.y + 16.0, bar.w - 16.0, 12.0, Align::Left, Weight::Regular, WHITE);
        }
    }
    fn on_tap(&mut self, _: &mut TapCtx, _: Rect, _: Vec2) -> Option<Action> {
        Some(Action::new("web.refresh"))
    }
}

/// Standard base64 decoding (padding optional, whitespace ignored).
fn base64_decode(s: &str) -> Option<Vec<u8>> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn texts(html: &str) -> Vec<(String, u8)> {
        html_lines(html).into_iter().map(|l| (l.text, l.level)).collect()
    }

    #[test]
    fn html_becomes_lines() {
        let h = "<html><head><title>T</title><style>p{color:red}</style></head><body>\
                 <h1>Big &amp; bold</h1><!-- hidden --><p>Hello <b>wor</b>ld</p>\
                 <script>alert('x < y')</script><ul><li>one</li><li>two<br>three</li></ul>\
                 <table><tr><td>a</td><td>b</td></tr></table>tail &#65;&unknown;</body></html>";
        assert_eq!(
            texts(h),
            [
                ("Big & bold".to_string(), 1),
                ("Hello world".to_string(), 0),
                ("- one".to_string(), 0),
                ("- two".to_string(), 0),
                ("three".to_string(), 0),
                ("a b".to_string(), 0),
                ("tail A&unknown;".to_string(), 0),
            ]
        );
        assert!(html_lines("   <p> </p> ").is_empty());
        assert_eq!(texts("plain text, no tags"), [("plain text, no tags".to_string(), 0)]);
        // unterminated tag and unterminated script do not hang or panic
        assert_eq!(texts("a <b"), [("a".to_string(), 0)]);
        assert!(texts("<script>never closed").is_empty());
    }

    #[test]
    fn site_parsing() {
        let s = sites(&json!({"sites": [{"name": "A", "up": true, "status": 200, "ms": 55, "error": null},
            {"name": "B", "up": false, "status": null, "ms": null, "error": "timed out"}]}));
        assert_eq!((s[0].up, s[0].status, s[0].ms), (true, Some(200), Some(55)));
        assert_eq!((s[1].up, s[1].error.as_deref()), (false, Some("timed out")));
        assert!(sites(&json!({})).is_empty());
    }

    #[test]
    fn base64_matches_vectors() {
        assert_eq!(base64_decode("Zm9vYmFy").unwrap(), b"foobar");
        assert_eq!(base64_decode("Zg==").unwrap(), b"f");
        assert!(base64_decode("a$b").is_none());
    }
}
