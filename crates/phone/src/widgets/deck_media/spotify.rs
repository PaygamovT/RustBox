//! `media-favorites`, `media-queue`, `spotify-library`, `playlists` (Spotify through the agent).

use macroquad::prelude::Vec2;
use serde_json::json;

use super::common::*;
use crate::core::layout::Rect;
use crate::ui::shapes::color;
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, SwipeDir, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("media-favorites", || Box::new(Favorites::default()));
    reg.register("media-queue", || Box::new(Queue::default()));
    reg.register("spotify-library", || Box::new(Library::default()));
    reg.register("playlists", || Box::new(Playlists::default()));
}

const HINT: &str = "Store your Spotify token in a secret and name it in the widget options";

fn mmss(ms: i64) -> String {
    fmt_ms(ms)
}

// ---------------------------------------------------------------- favorites

#[derive(Default)]
struct Favorites {
    heart: Option<Rect>,
    saved: Option<bool>,
}

impl WidgetImpl for Favorites {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.heart = None;
        let d = match feed(w, "spotify-now", HINT) {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let y = r.y + heading(cx, r, w, "SPOTIFY FAVORITES", "");
        let t = &d["track"];
        if t.is_null() {
            return message(cx, rect, "Nothing is playing on Spotify", false);
        }
        self.saved = d["saved"].as_bool();
        let s = ((r.bottom() - y) * 0.5).clamp(36.0, 90.0);
        let hr = Rect::new(r.x + r.w / 2.0 - s / 2.0, r.bottom() - s - 14.0, s, s);
        let col = match self.saved {
            Some(true) => good(),
            Some(false) => cx.fg(),
            None => cx.muted(),
        };
        heart(hr.x + s / 2.0, hr.y + s / 2.0, s * 0.8, self.saved == Some(true), col);
        let label = match self.saved {
            Some(true) => "In your library (tap to remove)",
            Some(false) => "Tap to save to your library",
            None => "This item cannot be saved",
        };
        cx.fonts.draw_aligned(label, r.x, r.bottom() - 2.0, r.w, 11.0, Align::Center, Weight::Regular, cx.muted());
        let ty = y + 4.0;
        cx.fonts.draw_aligned(str_of(t, "name"), r.x, ty + 16.0, r.w, 16.0, Align::Center, Weight::Bold, cx.fg());
        cx.fonts.draw_aligned(str_of(t, "artist"), r.x, ty + 34.0, r.w, 12.0, Align::Center, Weight::Regular, cx.muted());
        if self.saved.is_some() {
            self.heart = Some(Rect::new(rect.x, ty + 40.0, rect.w, rect.bottom() - ty - 40.0));
        }
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let r = self.heart.filter(|r| r.contains(pos.x, pos.y))?;
        let _ = r;
        Some(Action::with_args("spotify.save", json!({ "save": self.saved != Some(true) })))
    }
}

// ---------------------------------------------------------------- queue

#[derive(Clone)]
enum QHit {
    Track(String),
    Op(&'static str),
}

#[derive(Default)]
struct Queue {
    hits: Hits<QHit>,
    scroll: Scroll,
    visible: usize,
}

impl WidgetImpl for Queue {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let d = match feed(w, "spotify-queue", HINT) {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let device = d["device"].as_str().unwrap_or("");
        let mut y = r.y + heading(cx, r, w, "SPOTIFY QUEUE", device);
        let covers_on = w.opt_bool("covers", true);
        let covers = &d["covers"];
        let now = &d["playing"];
        if now.is_null() {
            return message(cx, rect, "Nothing is playing on Spotify (start a track first)", false);
        }
        let controls = w.opt_bool("controls", true);
        let wide = r.w >= 300.0;
        let head_h = if covers_on { 54.0 } else { 40.0 };
        let cs = head_h - 8.0;
        let mut tx = r.x;
        if covers_on {
            cover(cx, covers, "q", str_of(now, "id"), Rect::new(r.x, y, head_h, head_h));
            tx = r.x + head_h + 8.0;
        }
        let ctl_w = if controls && wide { 3.0 * 34.0 } else { 0.0 };
        cx.fonts.draw_aligned(str_of(now, "name"), tx, y + 18.0, r.right() - tx - ctl_w, 15.0, Align::Left, Weight::Bold, cx.fg());
        cx.fonts.draw_aligned(str_of(now, "artist"), tx, y + 36.0, r.right() - tx - ctl_w, 12.0, Align::Left, Weight::Regular, cx.muted());
        if controls {
            let fg = cx.fg();
            let track = cx.track();
            let acc = cx.accent();
            let playing = d["is_playing"] == true;
            let (cy, x0, step) = if wide { (y + head_h / 2.0, r.right() - ctl_w + 17.0, 34.0) } else { (y + head_h + 18.0, r.x + r.w / 2.0 - 40.0, 40.0) };
            let rad = if wide { 15.0 } else { 16.0 };
            let _ = cs;
            let a = round_icon(x0, cy, rad, track, true, |x, y, s, c| skip_icon(x, y, s * 0.8, false, c), fg);
            self.hits.add(a, QHit::Op("prev"));
            let b = round_icon(x0 + step, cy, rad + 1.0, acc, true, |x, y, s, c| if playing { pause_icon(x, y, s * 0.8, c) } else { play_icon(x, y, s * 0.8, c) }, color([255, 255, 255]));
            self.hits.add(b, QHit::Op("play_pause"));
            let c = round_icon(x0 + 2.0 * step, cy, rad, track, true, |x, y, s, c| skip_icon(x, y, s * 0.8, true, c), fg);
            self.hits.add(c, QHit::Op("next"));
            if !wide {
                y += 36.0;
            }
        }
        y += head_h + 6.0;
        let queue = d["queue"].as_array().cloned().unwrap_or_default();
        cx.fonts.draw_aligned("UP NEXT", r.x, y + 9.0, r.w, 10.0, Align::Left, Weight::Bold, cx.muted());
        y += 14.0;
        if queue.is_empty() {
            cx.fonts.draw_aligned("The queue is empty", r.x, y + 16.0, r.w, 12.0, Align::Left, Weight::Regular, cx.muted());
            return;
        }
        let area = Rect::new(r.x, y, r.w, r.bottom() - y);
        let note = Rect::new(r.x, y - 14.0, r.w, 12.0);
        let mut hits = std::mem::take(&mut self.hits);
        self.visible = draw_list(cx, area, note, &mut self.scroll, &mut hits, covers_on, queue.len(), |i| {
            let t = &queue[i];
            let dur = mmss(t["dur_ms"].as_i64().unwrap_or(0));
            let row = Row {
                title: str_of(t, "name").into(),
                sub: str_of(t, "artist").into(),
                right: dur,
                cover: covers_on.then(|| (covers, "q", str_of(t, "id").to_string())),
                current: false,
            };
            (row, QHit::Track(str_of(t, "uri").to_string()))
        });
        self.hits = hits;
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        match self.hits.at(pos.x, pos.y)?.1 {
            QHit::Track(uri) => Some(Action::with_args("spotify.play", json!({ "uri": uri }))),
            QHit::Op(op) => Some(Action::with_args("spotify.control", json!({ "op": op }))),
        }
    }

    fn on_swipe(&mut self, _cx: &mut TapCtx, _rect: Rect, _pos: Vec2, dir: SwipeDir) -> Option<Action> {
        self.scroll.swipe(dir, self.visible);
        None
    }
}

// ---------------------------------------------------------------- library

#[derive(Clone)]
enum LHit {
    Open(String),
    Back,
    Play(String),
}

#[derive(Default)]
struct Library {
    hits: Hits<LHit>,
    scroll: Scroll,
    visible: usize,
    /// Which list the scroll position belongs to (reset on change).
    shown: String,
}

impl WidgetImpl for Library {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let d = match feed(w, "spotify-lib", HINT) {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let covers_on = w.opt_bool("covers", true);
        let covers = &d["covers"];
        let open = &d["open"];
        let key = str_of(open, "id").to_string();
        if key != self.shown {
            self.shown = key;
            self.scroll.first = 0;
        }
        let mut hits = std::mem::take(&mut self.hits);
        if open.is_null() {
            let y = r.y + heading(cx, r, w, "SPOTIFY LIBRARY", "");
            let list = d["playlists"].as_array().cloned().unwrap_or_default();
            let note = Rect::new(r.x, r.y, r.w, 12.0);
            self.visible = draw_list(cx, Rect::new(r.x, y, r.w, r.bottom() - y), note, &mut self.scroll, &mut hits, covers_on, list.len(), |i| {
                let p = &list[i];
                let id = str_of(p, "id");
                let total = format!("{} tracks", p["total"].as_i64().unwrap_or(0));
                let ck = format!("pl:{id}");
                let row = Row {
                    title: str_of(p, "name").into(),
                    sub: total,
                    right: String::new(),
                    cover: (covers_on && id != "liked").then(|| (covers, "l", ck)),
                    current: false,
                };
                (row, LHit::Open(id.to_string()))
            });
        } else {
            let back = Rect::new(r.x, r.y, r.w, 22.0);
            cx.fonts.draw_aligned(&format!("<  {}", str_of(open, "name")), r.x, r.y + 14.0, r.w, 14.0, Align::Left, Weight::Bold, cx.accent());
            hits.add(back, LHit::Back);
            let y = r.y + 28.0;
            let tracks = open["tracks"].as_array().cloned().unwrap_or_default();
            if tracks.is_empty() {
                cx.fonts.draw_aligned("No playable tracks", r.x, y + 16.0, r.w, 12.0, Align::Left, Weight::Regular, cx.muted());
            }
            let note = Rect::new(r.x, r.y + 2.0, r.w, 12.0);
            self.visible = draw_list(cx, Rect::new(r.x, y, r.w, r.bottom() - y), note, &mut self.scroll, &mut hits, covers_on, tracks.len(), |i| {
                let t = &tracks[i];
                let dur = mmss(t["dur_ms"].as_i64().unwrap_or(0));
                let row = Row {
                    title: str_of(t, "name").into(),
                    sub: str_of(t, "artist").into(),
                    right: dur,
                    cover: covers_on.then(|| (covers, "l", str_of(t, "id").to_string())),
                    current: false,
                };
                (row, LHit::Play(str_of(t, "uri").to_string()))
            });
        }
        self.hits = hits;
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        match self.hits.at(pos.x, pos.y)?.1 {
            LHit::Open(id) => Some(Action::with_args("spotify.open", json!({ "id": id }))),
            LHit::Back => Some(Action::with_args("spotify.open", json!({ "id": "" }))),
            LHit::Play(uri) => Some(Action::with_args("spotify.play", json!({ "uri": uri }))),
        }
    }

    fn on_swipe(&mut self, _cx: &mut TapCtx, _rect: Rect, _pos: Vec2, dir: SwipeDir) -> Option<Action> {
        self.scroll.swipe(dir, self.visible);
        None
    }
}

// ---------------------------------------------------------------- playlists

#[derive(Default)]
struct Playlists {
    hits: Hits<usize>,
    scroll: Scroll,
    visible: usize,
}

/// Does the configured link point at the context Spotify is playing (`spotify:playlist:<id>`)?
pub fn is_context(link: &str, context: &str) -> bool {
    let id = context.rsplit(':').next().unwrap_or("");
    id.len() >= 5 && link.contains(id)
}

impl WidgetImpl for Playlists {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let lines = option_lines(w, "items");
        if lines.is_empty() {
            return message(cx, rect, "Add playlists in the widget options ('Name|link' per line)", false);
        }
        let r = cx.inner(rect);
        let (context, status, is_err) = match feed(w, "spotify-now", HINT) {
            Feed::Data(d) => (d["context"].as_str().unwrap_or("").to_string(), String::new(), false),
            Feed::Message(m, e) => (String::new(), if e { m } else { String::new() }, e),
        };
        let mut y = r.y + heading(cx, r, w, "PLAYLISTS", "");
        if is_err {
            let line = cx.fonts.ellipsize(&status, 11.0, r.w, Weight::Regular);
            cx.fonts.draw_aligned(&line, r.x, y + 9.0, r.w, 11.0, Align::Left, Weight::Regular, bad());
            y += 14.0;
        }
        let cols = grid_cols(lines.len(), r.w, 120.0);
        let gap = 6.0;
        let bw = (r.w - gap * (cols as f32 - 1.0)) / cols as f32;
        let bh = 44.0f32.min(((r.bottom() - y) / 2.0).max(30.0));
        let rows_total = lines.len().div_ceil(cols);
        let rows_visible = (((r.bottom() - y) / (bh + gap)) as usize).max(1);
        self.visible = rows_visible * cols;
        self.scroll.clamp(rows_total, rows_visible);
        for (slot, i) in (self.scroll.first * cols..lines.len()).take(self.visible).enumerate() {
            let (c, rw) = (slot % cols, slot / cols);
            let rr = Rect::new(r.x + c as f32 * (bw + gap), y + rw as f32 * (bh + gap), bw, bh);
            let name = line_name(&lines[i], &format!("Playlist {}", i + 1));
            button(cx, rr, &name, is_context(&lines[i], &context), true);
            self.hits.add(rr, i);
        }
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let (_, i) = self.hits.at(pos.x, pos.y)?;
        Some(Action::with_args("spotify.playlist", json!({ "index": i })))
    }

    fn on_swipe(&mut self, _cx: &mut TapCtx, _rect: Rect, _pos: Vec2, dir: SwipeDir) -> Option<Action> {
        let rows = (self.visible / 2).max(1);
        self.scroll.swipe(dir, rows);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_matching() {
        assert!(is_context("Mix|https://open.spotify.com/playlist/37i9dQZF1DX?si=1", "spotify:playlist:37i9dQZF1DX"));
        assert!(!is_context("Mix|spotify:playlist:abcdefgh", "spotify:playlist:37i9dQZF1DX"));
        assert!(!is_context("x", ""));
    }
}
