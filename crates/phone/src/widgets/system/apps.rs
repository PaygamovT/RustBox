//! `apps`: the computer's installed applications (`sys-apps` feed) as a tile grid with paging;
//! tap an app (twice when `confirm` is on) to open it on the computer (`sys.open`).
//!
//! A search field opens the panel's keyboard. No app icons (letter tiles), see the PARITY notes.

use macroquad::prelude::Vec2;
use serde_json::{json, Value};

use super::util::{paging, pill, series};
use crate::widgets::weather_personal::textinput;
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("apps", || Box::new(AppsWidget::default()));
}

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
}

pub fn parse(data: &Value) -> Vec<App> {
    data["apps"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    Some(App { id: x["id"].as_str()?.to_string(), name: x["name"].as_str()?.to_string() })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Pinned names (comma separated, case-insensitive) first in the given order, then A-Z.
pub fn order(mut apps: Vec<App>, pinned: &str) -> Vec<App> {
    let pins: Vec<String> = pinned.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
    let rank = |a: &App| pins.iter().position(|p| *p == a.name.to_lowercase()).unwrap_or(pins.len());
    apps.sort_by(|a, b| rank(a).cmp(&rank(b)).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    apps
}

/// Apps whose name contains every word of `text`.
pub fn matching(apps: Vec<App>, text: &str) -> Vec<App> {
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    apps.into_iter()
        .filter(|a| {
            let name = a.name.to_lowercase();
            words.iter().all(|w| name.contains(w.as_str()))
        })
        .collect()
}

fn search_text(w: &WidgetView) -> String {
    w.data.and_then(|d| d.data["search"].as_str()).unwrap_or("").trim().to_string()
}

#[derive(Debug, Clone, PartialEq)]
enum Hit {
    Open(String),
    Next,
    Search,
    Clear,
}

/// Tile rectangles of a grid of `cols` columns inside `r` for `n` tiles (rows that fit only).
pub fn tiles(r: Rect, cols: usize, tile_h: f32, n: usize) -> (Vec<Rect>, usize) {
    let cols = cols.max(1);
    let rows = ((r.h / tile_h).floor() as usize).max(1);
    let tw = r.w / cols as f32;
    let cap = rows * cols;
    (
        (0..n.min(cap))
            .map(|i| Rect::new(r.x + (i % cols) as f32 * tw, r.y + (i / cols) as f32 * tile_h, tw, tile_h))
            .collect(),
        cap,
    )
}

#[derive(Default)]
struct AppsWidget {
    page: usize,
    armed: Option<(String, f64)>,
    hits: Vec<(Rect, Hit)>,
}

impl WidgetImpl for AppsWidget {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let r = cx.inner(rect);
        if r.w < 8.0 || r.h < 8.0 {
            return;
        }
        let ts = (r.h * 0.07).clamp(11.0, 16.0);
        let data = w.first_feed_data();
        let search = if w.opt_bool("search", true) { search_text(w) } else { String::new() };
        let apps = data.map(|d| matching(order(parse(d), w.opt_str("pinned").unwrap_or("")), &search)).unwrap_or_default();
        let title = w.opt_str("title").filter(|t| !t.is_empty()).unwrap_or("Apps");
        cx.fonts.draw_fit(title, r.x, r.y + ts + 1.0, ts + 1.0, r.w * 0.6, 0.0, Weight::Bold, cx.fg());
        if !apps.is_empty() {
            cx.fonts.draw_fit(&apps.len().to_string(), r.right(), r.y + ts + 1.0, ts, r.w * 0.3, 1.0, Weight::Regular, cx.muted());
        }
        let msg = |cx: &DrawCtx, m: &str| crate::ui::empty::draw(cx, r, m);
        let Some(d) = data else {
            msg(cx, "Loading…");
            return;
        };
        if !d["supported"].as_bool().unwrap_or(true) {
            msg(cx, "The apps list is not available on this computer");
            return;
        }
        if apps.is_empty() && search.is_empty() {
            msg(cx, "No apps found");
            return;
        }
        let top = r.y + ts + 12.0;
        let foot = 24.0;
        if w.opt_bool("search", true) {
            let field = Rect::new(r.x, r.bottom() - foot + 2.0, (r.w - 80.0).min(260.0), foot - 2.0);
            rounded_rect(field, field.h / 2.0, cx.track());
            let (text, col) = if search.is_empty() { ("Search apps", cx.muted()) } else { (search.as_str(), cx.fg()) };
            let room = field.w - 20.0 - if search.is_empty() { 0.0 } else { 18.0 };
            cx.fonts.draw_aligned(text, field.x + 10.0, field.y + 15.0, room, 11.0, Align::Left, Weight::Regular, col);
            if !search.is_empty() {
                let clear = Rect::new(field.right() - 28.0, field.y - 4.0, 28.0, field.h + 8.0);
                cx.fonts.draw_fit("×", clear.x + 14.0, field.y + 16.0, 15.0, 14.0, 0.5, Weight::Bold, cx.muted());
                self.hits.push((clear, Hit::Clear));
            }
            self.hits.push((field, Hit::Search));
        }
        if apps.is_empty() {
            let grid = Rect::new(r.x, top, r.w, r.bottom() - top - foot);
            return crate::ui::empty::draw(cx, grid, "No matching apps");
        }
        let grid = Rect::new(r.x, top, r.w, r.bottom() - top - foot);
        let cols = ((r.w / 90.0).floor() as usize).clamp(2, 8);
        // a low tile has one row, as high as the space
        let tile_h = grid.h.clamp(34.0, 64.0);
        let (_, cap) = tiles(grid, cols, tile_h, 0);
        let (a, b, pages) = paging(apps.len(), cap, self.page);
        let (rects, _) = tiles(grid, cols, tile_h, b - a);
        let confirm = w.opt_bool("confirm", true);
        for (app, rr) in apps[a..b].iter().zip(&rects) {
            let armed = self.armed.as_ref().is_some_and(|(id, t)| *id == app.id && w.time - *t < 4.0);
            let cxm = rr.x + rr.w / 2.0;
            let (rad, above) = (((tile_h - 20.0) / 2.0).clamp(8.0, 15.0), if tile_h < 60.0 { 0.0 } else { 8.0 });
            if armed {
                rounded_rect(rr.inset(2.0), 10.0, cx.track());
            }
            circle(cxm, rr.y + above + rad, rad, series(cx, app.name.bytes().fold(0usize, |a, b| a + b as usize) % 4));
            let letter = app.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
            cx.fonts.draw_fit(&letter, cxm, rr.y + above + rad * 1.4, rad * 1.13, rad * 1.4, 0.5, Weight::Bold, macroquad::prelude::WHITE);
            let label = if armed && confirm { "Tap again to open" } else { &app.name };
            // long names are cut before they become unreadable
            let size = cx.fonts.fit_size(label, 11.0, rr.w - 6.0, Weight::Regular).max(9.0);
            let base = rr.bottom() - if tile_h < 60.0 { 3.0 } else { 6.0 };
            cx.fonts.draw_aligned(label, rr.x + 3.0, base, rr.w - 6.0, size, Align::Center, Weight::Regular, if armed { cx.fg() } else { cx.muted() });
            self.hits.push((*rr, Hit::Open(app.id.clone())));
        }
        if pages > 1 {
            let pr = Rect::new(r.right() - 74.0, r.bottom() - foot + 2.0, 74.0, foot - 2.0);
            pill(cx, pr, &format!("{}/{} ›", self.page.min(pages - 1) + 1, pages), cx.track(), cx.fg());
            self.hits.push((pr, Hit::Next));
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let (_, hit) = self.hits.iter().find(|(r, _)| r.contains(pos.x, pos.y))?.clone();
        let id = match hit {
            Hit::Open(id) => id,
            Hit::Next => {
                self.page += 1;
                return None;
            }
            Hit::Clear => {
                self.page = 0;
                cx.put_data(json!({ "search": "" }));
                return None;
            }
            Hit::Search => {
                self.page = 0;
                textinput::open(textinput::Request {
                    page: cx.view.page.to_string(),
                    widget: cx.view.widget.id.clone(),
                    title: "Search apps".into(),
                    text: search_text(cx.view),
                    multiline: false,
                    max_len: 40,
                    finish: Box::new(|t| json!({ "search": t })),
                });
                return None;
            }
        };
        let now = cx.view.time;
        let confirm = cx.view.opt_bool("confirm", true);
        let armed = self.armed.take().is_some_and(|(a, t)| a == id && now - t < 4.0);
        if confirm && !armed {
            self.armed = Some((id, now));
            return None;
        }
        cx.toast("Opening…");
        Some(Action::with_args("sys.open", json!({"id": id})))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::{ClockTime, Histories, Palette};
    use rustbox_protocol::{FeedEvent, Theme, Widget};
    use std::collections::HashMap;

    fn list() -> Vec<App> {
        parse(&json!({"apps": [{"id": "3", "name": "Zed"}, {"id": "1", "name": "Notepad"}, {"id": "2", "name": "chrome"}, {"name": "no id"}]}))
    }

    #[test]
    fn parse_and_pin() {
        let l = list();
        assert_eq!(l.len(), 3);
        let names: Vec<_> = order(l.clone(), "").iter().map(|a| a.name.clone()).collect();
        assert_eq!(names, ["chrome", "Notepad", "Zed"]);
        let names: Vec<_> = order(l, " zed , CHROME").iter().map(|a| a.name.clone()).collect();
        assert_eq!(names, ["Zed", "chrome", "Notepad"]);
    }

    #[test]
    fn search_by_words() {
        let names = |t: &str| matching(list(), t).into_iter().map(|a| a.name).collect::<Vec<_>>();
        assert_eq!(names("NOTE").len(), 1);
        assert_eq!(names("ro ch"), ["chrome"], "any order");
        assert_eq!(names("").len(), 3);
        assert!(names("chrome zed").is_empty());
    }

    #[test]
    fn tile_grid() {
        let (t, cap) = tiles(Rect::new(0.0, 0.0, 400.0, 130.0), 4, 64.0, 100);
        assert_eq!(cap, 8);
        assert_eq!(t.len(), 8);
        assert_eq!((t[5].x, t[5].y), (100.0, 64.0));
        assert_eq!(tiles(Rect::new(0.0, 0.0, 10.0, 10.0), 0, 64.0, 3).0.len(), 1);
    }

    fn tap_at(w: &mut AppsWidget, confirm: bool, time: f64) -> Option<Action> {
        let widget = Widget { id: "w".into(), kind: "apps".into(), options: json!({"confirm": confirm}).as_object().cloned().unwrap(), ..Widget::default() };
        let theme = Theme::default();
        let (feeds, hist): (HashMap<String, FeedEvent>, Histories) = (HashMap::new(), Histories::default());
        let view = WidgetView { page: "p", widget: &widget, state: None, feeds: &feeds, data: None, theme: &theme, pal: Palette::from_theme(&theme), history: &hist, now: ClockTime::now(), time };
        let mut cx = TapCtx::new(&view);
        w.on_tap(&mut cx, Rect::default(), Vec2::new(5.0, 5.0))
    }

    #[test]
    fn open_needs_two_taps_when_confirming() {
        let mut w = AppsWidget { hits: vec![(Rect::new(0.0, 0.0, 50.0, 50.0), Hit::Open("abc".into()))], ..Default::default() };
        assert_eq!(tap_at(&mut w, true, 0.0), None);
        let a = tap_at(&mut w, true, 1.0).unwrap();
        assert_eq!((a.name.as_str(), a.args), ("sys.open", json!({"id": "abc"})));
        assert_eq!(tap_at(&mut w, true, 2.0), None); // armed afresh
        assert_eq!(tap_at(&mut w, true, 10.0), None); // too late
        assert!(tap_at(&mut w, false, 11.0).is_some()); // confirm off: one tap
        let mut p = AppsWidget { hits: vec![(Rect::new(0.0, 0.0, 50.0, 50.0), Hit::Next)], ..Default::default() };
        assert_eq!(tap_at(&mut p, false, 0.0), None);
        assert_eq!(p.page, 1);
    }
}
