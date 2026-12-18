//! `plex-queue`, `plex-playlists` (Plex through the agent) and `phone-queue` (not available).

use macroquad::prelude::Vec2;
use serde_json::{json, Value};

use super::common::*;
use crate::core::layout::Rect;
use crate::ui::shapes::progress_bar;
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, SwipeDir, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("plex-queue", || Box::new(PlexQueue::default()));
    reg.register("plex-playlists", || Box::new(PlexPlaylists::default()));
    reg.register("phone-queue", || Box::new(PhoneQueue));
}

const HINT: &str = "Set the Plex server address and a token secret in the widget options";

#[derive(Default)]
struct PlexQueue {
    hits: Hits<String>,
    scroll: Scroll,
    visible: usize,
}

impl WidgetImpl for PlexQueue {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let d = match feed(w, "plex-queue", HINT) {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        if d["player"].is_null() {
            let others = d["players"].as_array().map_or(0, Vec::len);
            let msg = if others > 0 { "That Plex player is not playing" } else { "No Plex player is playing" };
            return message(cx, rect, msg, false);
        }
        let r = cx.inner(rect);
        let mut y = r.y + heading(cx, r, w, "PLEX QUEUE", str_of(d, "player"));
        let now = &d["now"];
        cx.fonts.draw_aligned(str_of(now, "title"), r.x, y + 16.0, r.w, 15.0, Align::Left, Weight::Bold, cx.fg());
        let sub = match (str_of(now, "artist"), str_of(now, "album")) {
            (a, "") => a.to_string(),
            ("", b) => b.to_string(),
            (a, b) => format!("{a} - {b}"),
        };
        cx.fonts.draw_aligned(&sub, r.x, y + 33.0, r.w, 12.0, Align::Left, Weight::Regular, cx.muted());
        let dur = now["dur_ms"].as_i64().unwrap_or(0);
        let pos = now["pos_ms"].as_i64().unwrap_or(0);
        if dur > 0 {
            progress_bar(Rect::new(r.x, y + 40.0, r.w, 4.0), pos as f32 / dur as f32, cx.track(), cx.accent());
        }
        y += 52.0;
        let queue = d["queue"].as_array().cloned().unwrap_or_default();
        if queue.is_empty() {
            let note = d["note"].as_str().unwrap_or("The queue is empty");
            cx.fonts.draw_aligned(note, r.x, y + 14.0, r.w, 12.0, Align::Left, Weight::Regular, cx.muted());
            return;
        }
        let covers = serde_json::Value::Null;
        let mut hits = std::mem::take(&mut self.hits);
        self.visible = draw_list(cx, Rect::new(r.x, y, r.w, r.bottom() - y), Rect::new(r.x, y - 14.0, r.w, 12.0), &mut self.scroll, &mut hits, false, queue.len(), |i| {
            let t = &queue[i];
            let row = Row {
                title: str_of(t, "title").into(),
                sub: str_of(t, "artist").into(),
                right: fmt_ms(t["dur_ms"].as_i64().unwrap_or(0)),
                cover: None::<(&Value, &'static str, String)>,
                current: t["current"] == true,
            };
            let _ = &covers;
            (row, str_of(t, "id").to_string())
        });
        self.hits = hits;
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let (_, id) = self.hits.at(pos.x, pos.y)?;
        Some(Action::with_args("plex.play", json!({ "id": id })))
    }

    fn on_swipe(&mut self, _cx: &mut TapCtx, _rect: Rect, _pos: Vec2, dir: SwipeDir) -> Option<Action> {
        self.scroll.swipe(dir, self.visible);
        None
    }
}

#[derive(Default)]
struct PlexPlaylists {
    hits: Hits<String>,
    scroll: Scroll,
    visible: usize,
}

/// Playlists to show: all when `ids` is empty, else the ones whose id or title is listed.
pub fn filter_playlists<'a>(list: &'a [Value], ids: &[String]) -> Vec<&'a Value> {
    list.iter()
        .filter(|p| ids.is_empty() || ids.iter().any(|i| i == str_of(p, "id") || i.eq_ignore_ascii_case(str_of(p, "title"))))
        .collect()
}

/// `3_600_000` ms -> `1h 00m`, `540_000` -> `9m`.
fn hours(ms: i64) -> String {
    let m = ms.max(0) / 60_000;
    if m >= 60 {
        format!("{}h {:02}m", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

impl WidgetImpl for PlexPlaylists {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let d = match feed(w, "plex-playlists", HINT) {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let player = d["players"].as_array().and_then(|p| p.first()).and_then(Value::as_str).unwrap_or("no player found");
        let y = r.y + heading(cx, r, w, "PLEX PLAYLISTS", player);
        let all = d["playlists"].as_array().cloned().unwrap_or_default();
        let ids = option_lines(w, "ids");
        let list = filter_playlists(&all, &ids);
        if list.is_empty() {
            return message(cx, rect, "No audio playlists on the server", false);
        }
        let mut hits = std::mem::take(&mut self.hits);
        self.visible = draw_list(cx, Rect::new(r.x, y, r.w, r.bottom() - y), Rect::new(r.x, r.y, r.w, 12.0), &mut self.scroll, &mut hits, false, list.len(), |i| {
            let p = list[i];
            let row = Row {
                title: str_of(p, "title").into(),
                sub: format!("{} tracks", p["count"].as_i64().unwrap_or(0)),
                right: hours(p["dur_ms"].as_i64().unwrap_or(0)),
                cover: None::<(&Value, &'static str, String)>,
                current: false,
            };
            (row, str_of(p, "id").to_string())
        });
        self.hits = hits;
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let (_, id) = self.hits.at(pos.x, pos.y)?;
        Some(Action::with_args("plex.playlist", json!({ "id": id })))
    }

    fn on_swipe(&mut self, _cx: &mut TapCtx, _rect: Rect, _pos: Vec2, dir: SwipeDir) -> Option<Action> {
        self.scroll.swipe(dir, self.visible);
        None
    }
}

/// The queue of the music app on this phone would need an Android media-session bridge, which
/// RustBox does not have: the widget says so instead of showing nothing.
struct PhoneQueue;

impl WidgetImpl for PhoneQueue {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        heading(cx, r, w, "PHONE QUEUE", "");
        message(cx, rect, "The phone's music queue needs an Android media-session bridge that RustBox does not include yet", false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist_filter_by_id_or_title() {
        let l = vec![json!({ "id": "1", "title": "Chill" }), json!({ "id": "2", "title": "Gym" })];
        assert_eq!(filter_playlists(&l, &[]).len(), 2);
        assert_eq!(filter_playlists(&l, &["gym".into()]).len(), 1);
        assert_eq!(str_of(filter_playlists(&l, &["1".into()])[0], "title"), "Chill");
        assert!(filter_playlists(&l, &["nope".into()]).is_empty());
    }

    #[test]
    fn duration_text() {
        assert_eq!(hours(3_600_000), "1h 00m");
        assert_eq!(hours(540_000), "9m");
        assert_eq!(hours(-1), "0m");
    }
}
