//! `feeds` (RSS/Atom headlines), `hackernews` and `guba`: scrolling headline lists (a vertical
//! swipe turns the page).

use macroquad::prelude::Vec2;
use serde_json::Value;

use super::util::{age, draw_entries, draw_feed_state, feed_of, Entry, Feed, Pager};
use crate::core::layout::Rect;
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, SwipeDir, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("feeds", || Box::new(Feeds::default()));
    reg.register("hackernews", || Box::new(HackerNews::default()));
    reg.register("guba", || Box::new(Guba::default()));
}

/// Title row (muted, bold) with an optional right-hand note; returns its height.
fn head(cx: &DrawCtx, r: Rect, title: &str, note: &str) -> f32 {
    if title.is_empty() && note.is_empty() {
        return 0.0;
    }
    cx.fonts.draw_aligned(title, r.x, r.y + 11.0, r.w, 12.0, Align::Left, Weight::Bold, cx.muted());
    cx.fonts.draw_aligned(note, r.x, r.y + 11.0, r.w, 10.0, Align::Right, Weight::Regular, cx.muted());
    18.0
}

/// A feed item as `(title, link, source, t)`.
#[derive(Debug, PartialEq)]
pub struct Headline {
    pub title: String,
    pub link: String,
    pub source: String,
    pub t: Option<i64>,
}

/// Headlines of a `feeds` feed, optionally only those of the feed named `only`.
pub fn headlines(d: &Value, only: &str) -> Vec<Headline> {
    let only = only.trim().to_lowercase();
    d["items"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|i| only.is_empty() || i["source"].as_str().is_some_and(|s| s.to_lowercase() == only))
                .map(|i| Headline {
                    title: i["title"].as_str().unwrap_or("").to_string(),
                    link: i["link"].as_str().unwrap_or("").to_string(),
                    source: i["source"].as_str().unwrap_or("").to_string(),
                    t: i["t"].as_i64(),
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Default)]
struct Feeds {
    pager: Pager,
    /// Links of the headlines of the last frame (index = entry index).
    links: Vec<String>,
}

impl WidgetImpl for Feeds {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let f = feed_of(w);
        if draw_feed_state(cx, rect, "News", "Add feed addresses in the widget options", &f) {
            return;
        }
        let Feed::Data(d, now) = f else { return };
        let r = cx.inner(rect);
        let list = headlines(d, w.opt_str("feed").unwrap_or(""));
        let y = head(cx, r, w.opt_str("title").unwrap_or(""), "");
        let body = Rect::new(r.x, r.y + y, r.w, r.h - y);
        let (src, time) = (w.opt_bool("showSource", true), w.opt_bool("showTime", true));
        let lines = w.opt_str("lines").and_then(|l| l.parse().ok()).unwrap_or(1usize).clamp(1, 3);
        let entries: Vec<Entry> = list
            .iter()
            .map(|h| {
                let mut meta = Vec::new();
                if src && !h.source.is_empty() {
                    meta.push(h.source.clone());
                }
                let a = if time { age(now, h.t) } else { String::new() };
                if !a.is_empty() {
                    meta.push(a);
                }
                Entry { lead: String::new(), text: h.title.clone(), meta: meta.join(" - ") }
            })
            .collect();
        if entries.is_empty() {
            let errs: Vec<&str> = d["feeds"].as_array().into_iter().flatten().filter_map(|f| f["error"].as_str()).collect();
            return super::util::message(cx, rect, "News", errs.first().copied().unwrap_or("No headlines"));
        }
        self.links = list.into_iter().map(|h| h.link).collect();
        draw_entries(cx, body, &entries, lines, &mut self.pager);
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        let _ = rect;
        if cx.view.opt_bool("open", false) {
            if let Some(link) = self.pager.hit(pos.y).and_then(|i| self.links.get(i)).filter(|l| !l.is_empty()) {
                cx.toast("Opening on the PC");
                return Some(Action::with_args("feeds.open", serde_json::json!({ "link": link })));
            }
        }
        Some(Action::new("web.refresh"))
    }

    fn on_swipe(&mut self, _: &mut TapCtx, _: Rect, _: Vec2, dir: SwipeDir) -> Option<Action> {
        self.pager.swipe(dir == SwipeDir::Up, self.links.len());
        None
    }
}

#[derive(Default)]
struct HackerNews {
    pager: Pager,
    total: usize,
}

/// Entries of the `hackernews` feed: rank, title and `points - comments - domain - age`.
pub fn hn_entries(d: &Value, now: i64) -> Vec<Entry> {
    d["stories"]
        .as_array()
        .map(|a| {
            a.iter()
                .enumerate()
                .map(|(i, s)| {
                    let mut meta = vec![
                        format!("{} pts", s["score"].as_i64().unwrap_or(0)),
                        format!("{} comments", s["comments"].as_i64().unwrap_or(0)),
                    ];
                    if let Some(dom) = s["domain"].as_str().filter(|d| !d.is_empty()) {
                        meta.push(dom.to_string());
                    }
                    let a = age(now, s["t"].as_i64());
                    if !a.is_empty() {
                        meta.push(a);
                    }
                    Entry { lead: (i + 1).to_string(), text: s["title"].as_str().unwrap_or("").to_string(), meta: meta.join(" - ") }
                })
                .collect()
        })
        .unwrap_or_default()
}

impl WidgetImpl for HackerNews {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let f = feed_of(w);
        if draw_feed_state(cx, rect, "Hacker News", "", &f) {
            return;
        }
        let Feed::Data(d, now) = f else { return };
        let r = cx.inner(rect);
        let y = head(cx, r, "Hacker News", "front page");
        let entries = hn_entries(d, now);
        self.total = entries.len();
        let body = Rect::new(r.x, r.y + y, r.w, r.h - y);
        draw_entries(cx, body, &entries, if body.h > 150.0 { 2 } else { 1 }, &mut self.pager);
    }
    fn on_tap(&mut self, _: &mut TapCtx, _: Rect, _: Vec2) -> Option<Action> {
        Some(Action::new("web.refresh"))
    }
    fn on_swipe(&mut self, _: &mut TapCtx, _: Rect, _: Vec2, dir: SwipeDir) -> Option<Action> {
        self.pager.swipe(dir == SwipeDir::Up, self.total);
        None
    }
}

#[derive(Default)]
struct Guba {
    pager: Pager,
    total: usize,
}

/// Entries of the `guba` feed: title and `author - reads - comments - time`.
pub fn guba_entries(d: &Value) -> Vec<Entry> {
    d["posts"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|p| {
                    let mut meta = Vec::new();
                    if let Some(u) = p["author"].as_str().filter(|u| !u.is_empty()) {
                        meta.push(u.to_string());
                    }
                    meta.push(format!("{} reads", p["reads"].as_i64().unwrap_or(0)));
                    meta.push(format!("{} replies", p["comments"].as_i64().unwrap_or(0)));
                    // "2026-01-01 10:00:00" -> "01-01 10:00"
                    if let Some(t) = p["time"].as_str().filter(|t| t.len() >= 16) {
                        meta.push(t[5..16].to_string());
                    }
                    Entry { lead: String::new(), text: p["title"].as_str().unwrap_or("").to_string(), meta: meta.join(" - ") }
                })
                .collect()
        })
        .unwrap_or_default()
}

impl WidgetImpl for Guba {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let f = feed_of(w);
        if draw_feed_state(cx, rect, "Stock forum", "Set a six-digit stock code in the widget options", &f) {
            return;
        }
        let Feed::Data(d, _) = f else { return };
        let r = cx.inner(rect);
        let y = head(cx, r, "Stock forum", d["code"].as_str().unwrap_or(""));
        let entries = guba_entries(d);
        self.total = entries.len();
        if entries.is_empty() {
            return super::util::message(cx, rect, "Stock forum", "No posts");
        }
        let body = Rect::new(r.x, r.y + y, r.w, r.h - y);
        draw_entries(cx, body, &entries, 2, &mut self.pager);
    }
    fn on_tap(&mut self, _: &mut TapCtx, _: Rect, _: Vec2) -> Option<Action> {
        Some(Action::new("web.refresh"))
    }
    fn on_swipe(&mut self, _: &mut TapCtx, _: Rect, _: Vec2, dir: SwipeDir) -> Option<Action> {
        self.pager.swipe(dir == SwipeDir::Up, self.total);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn headline_filter_is_case_insensitive() {
        let d = json!({"items": [
            {"title": "a", "link": "https://x/1", "source": "BBC", "t": 5},
            {"title": "b", "link": "", "source": "Other", "t": null}]});
        assert_eq!(headlines(&d, "").len(), 2);
        let only = headlines(&d, " bbc ");
        assert_eq!((only.len(), only[0].t), (1, Some(5)));
        assert!(headlines(&json!({}), "").is_empty());
    }

    #[test]
    fn hn_and_guba_entries() {
        let now = 10_000_000;
        let e = hn_entries(&json!({"stories": [{"title": "T", "score": 42, "comments": 7, "domain": "x.org", "t": now - 120_000}]}), now);
        assert_eq!((e[0].lead.as_str(), e[0].meta.as_str()), ("1", "42 pts - 7 comments - x.org - 2m"));
        let g = guba_entries(&json!({"posts": [{"title": "hi", "author": "u", "reads": 9, "comments": 2, "time": "2026-01-01 10:00:00"}]}));
        assert_eq!(g[0].meta, "u - 9 reads - 2 replies - 01-01 10:00");
    }
}
