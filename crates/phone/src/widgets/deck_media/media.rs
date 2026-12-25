//! `media-sources`, `media-remote`, `media-seek`, `media-modes`, `media-sleep`: they all read the
//! agent's `dmedia` feed (every Windows media session) and operate the player they resolve.

use macroquad::prelude::Vec2;
use serde_json::{json, Value};

use super::common::*;
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, color, progress_bar, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, SwipeDir, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("media-sources", || Box::new(Sources::default()));
    reg.register("media-remote", || Box::new(Remote::default()));
    reg.register("media-seek", || Box::new(Seek::default()));
    reg.register("media-modes", || Box::new(Modes::default()));
    reg.register("media-sleep", || Box::new(Sleep::default()));
}

const HINT: &str = "Waiting for the media sessions...";

/// The session this widget operates, or the message to show instead.
fn session<'a>(w: &'a WidgetView) -> Result<(&'a Value, &'a Value), (String, bool)> {
    match feed(w, "dmedia", HINT) {
        Feed::Message(m, e) => Err((m, e)),
        Feed::Data(d) => {
            let pinned = w.opt_str("player").unwrap_or("").trim();
            match pick_session(d, pinned) {
                Some(s) => Ok((d, s)),
                None if pinned.is_empty() => Err(("No media player is running".into(), false)),
                None => Err((format!("'{pinned}' is not running"), false)),
            }
        }
    }
}

/// App, title and artist centred in `r`; lines that do not fit the height are left out.
fn now_playing(cx: &DrawCtx, r: Rect, s: &Value, big: bool) {
    let app = str_of(s, "app");
    let title = if str_of(s, "title").is_empty() { "Nothing playing" } else { str_of(s, "title") };
    let (ts, ss) = if big && r.h > 90.0 { (20.0, 14.0) } else { (15.0, 12.0) };
    let title_y = r.y + 14.0 + ts + 2.0;
    if r.h > 36.0 {
        cx.fonts.draw_aligned(&app.to_uppercase(), r.x, r.y + 11.0, r.w, 11.0, Align::Center, Weight::Regular, cx.muted());
    }
    let ty = if r.h > 36.0 { title_y } else { r.y + r.h / 2.0 + ts * 0.35 };
    cx.fonts.draw_aligned(title, r.x, ty, r.w, ts, Align::Center, Weight::Bold, cx.fg());
    if r.h >= 14.0 + ts + ss + 8.0 {
        cx.fonts.draw_aligned(str_of(s, "artist"), r.x, title_y + ss + 4.0, r.w, ss, Align::Center, Weight::Regular, cx.muted());
    }
}

fn status_icon(s: &Value, cx: f32, cy: f32, size: f32, col: macroquad::prelude::Color) {
    if str_of(s, "status") == "playing" {
        play_icon(cx, cy, size, col);
    } else {
        pause_icon(cx, cy, size, col);
    }
}

// ---------------------------------------------------------------- sources

#[derive(Default)]
struct Sources {
    hits: Hits<String>,
    scroll: Scroll,
    visible: usize,
}

impl WidgetImpl for Sources {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let d = match feed(w, "dmedia", HINT) {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let list = d["sessions"].as_array().cloned().unwrap_or_default();
        let y0 = r.y + heading(cx, r, w, "MEDIA SOURCES", "");
        if list.is_empty() {
            return message(cx, rect, "No media player is running", false);
        }
        let row_h = 40.0;
        self.visible = (((r.bottom() - y0) / row_h) as usize).max(1);
        self.scroll.clamp(list.len(), self.visible);
        let sel = d["selected"].as_str().unwrap_or("");
        for (i, s) in list.iter().skip(self.scroll.first).take(self.visible).enumerate() {
            let rr = Rect::new(r.x, y0 + i as f32 * row_h, r.w, row_h - 4.0);
            let on = str_of(s, "id").eq_ignore_ascii_case(sel);
            rounded_rect(rr, 7.0, if on { tint(cx, 0.3) } else { cx.track() });
            if on {
                rounded_rect(Rect::new(rr.x, rr.y + 4.0, 3.0, rr.h - 8.0), 1.5, cx.accent());
            }
            status_icon(s, rr.x + 18.0, rr.y + rr.h / 2.0, 11.0, if on { cx.accent() } else { cx.muted() });
            let tw = rr.w - 40.0;
            cx.fonts.draw_aligned(str_of(s, "app"), rr.x + 34.0, rr.y + 15.0, tw, 13.0, Align::Left, Weight::Bold, cx.fg());
            let sub = match (str_of(s, "title"), str_of(s, "artist")) {
                ("", _) => String::from("-"),
                (t, "") => t.to_string(),
                (t, a) => format!("{t} - {a}"),
            };
            cx.fonts.draw_aligned(&sub, rr.x + 34.0, rr.y + 29.0, tw, 11.0, Align::Left, Weight::Regular, cx.muted());
            self.hits.add(rr, str_of(s, "id").to_string());
        }
        if list.len() > self.visible {
            let note = format!("{}-{} of {}", self.scroll.first + 1, (self.scroll.first + self.visible).min(list.len()), list.len());
            cx.fonts.draw_aligned(&note, r.x, r.y + 11.0, r.w, 11.0, Align::Right, Weight::Regular, cx.muted());
        }
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let (_, id) = self.hits.at(pos.x, pos.y)?;
        Some(Action::with_args("dmedia.select", json!({ "id": id })))
    }

    fn on_swipe(&mut self, _cx: &mut TapCtx, _rect: Rect, _pos: Vec2, dir: SwipeDir) -> Option<Action> {
        self.scroll.swipe(dir, self.visible);
        None
    }
}

// ---------------------------------------------------------------- remote

#[derive(Clone)]
enum RemoteHit {
    Op(&'static str),
    Select(String),
}

#[derive(Default)]
struct Remote {
    hits: Hits<RemoteHit>,
}

impl WidgetImpl for Remote {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let (d, s) = match session(w) {
            Ok(x) => x,
            Err((m, e)) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let mut y = r.y + heading(cx, r, w, "MEDIA REMOTE", "");
        if w.opt_bool("showSources", false) {
            let list = d["sessions"].as_array().cloned().unwrap_or_default();
            let n = list.len().max(1);
            let cw = (r.w / n as f32).min(110.0);
            let sel = str_of(s, "id");
            for (i, o) in list.iter().enumerate() {
                let rr = Rect::new(r.x + i as f32 * (cw + 4.0), y, cw, 24.0);
                if rr.right() > r.right() + 1.0 {
                    break;
                }
                button(cx, rr, str_of(o, "app"), str_of(o, "id") == sel, true);
                self.hits.add(rr, RemoteHit::Select(str_of(o, "id").to_string()));
            }
            y += 30.0;
        }
        let rad = (r.h * 0.17).min(r.w * 0.1).clamp(16.0, 32.0);
        let cy = r.bottom() - rad - 2.0;
        now_playing(cx, Rect::new(r.x, y, r.w, (cy - rad - y).max(10.0)), s, r.h > 150.0);
        let gap = (r.w * 0.2).min(110.0);
        let fg = cx.fg();
        let acc = cx.accent();
        let track = cx.track();
        let (cp, cn, ct) = (s["can_prev"] == true, s["can_next"] == true, s["can_toggle"] == true);
        let mid = r.x + r.w / 2.0;
        let a = round_icon(mid - gap, cy, rad * 0.8, track, cp, |x, y, s, c| skip_icon(x, y, s * 0.8, false, c), fg);
        self.hits.add(a, RemoteHit::Op("prev"));
        let playing = str_of(s, "status") == "playing";
        let b = round_icon(mid, cy, rad, acc, ct, |x, y, s, c| if playing { pause_icon(x, y, s * 0.8, c) } else { play_icon(x, y, s * 0.8, c) }, color([255, 255, 255]));
        self.hits.add(b, RemoteHit::Op("play_pause"));
        let c = round_icon(mid + gap, cy, rad * 0.8, track, cn, |x, y, s, c| skip_icon(x, y, s * 0.8, true, c), fg);
        self.hits.add(c, RemoteHit::Op("next"));
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        match self.hits.at(pos.x, pos.y)?.1 {
            RemoteHit::Op(op) => Some(Action::with_args("dmedia.control", json!({ "op": op }))),
            RemoteHit::Select(id) => Some(Action::with_args("dmedia.select", json!({ "id": id }))),
        }
    }
}

// ---------------------------------------------------------------- seek

#[derive(Clone)]
enum SeekHit {
    Bar(Rect),
    Skip(i64),
}

#[derive(Default)]
struct Seek {
    hits: Hits<SeekHit>,
    dur: i64,
}

impl WidgetImpl for Seek {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let (_, s) = match session(w) {
            Ok(x) => x,
            Err((m, e)) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let y = r.y + heading(cx, r, w, "PLAYBACK POSITION", "");
        let dur = s["dur_ms"].as_i64().unwrap_or(0);
        let pos = s["pos_ms"].as_i64().unwrap_or(0).clamp(0, dur.max(0));
        let can = s["can_seek"] == true && dur > 0;
        self.dur = if can { dur } else { 0 };
        // a low tile has the times beside the bar and no room for reasons
        let low = r.h < 160.0;
        let (left, right) = (fmt_ms(pos), if dur > 0 { fmt_ms(dur) } else { "--:--".into() });
        let bar_y = if low { r.bottom() - 24.0 - 19.0 } else { r.y + r.h * 0.55 };
        let bar = if low {
            let tw = cx.fonts.width(&left, 10.5, Weight::Bold).max(cx.fonts.width(&right, 10.5, Weight::Regular)) + 8.0;
            Rect::new(r.x + tw, bar_y, (r.w - 2.0 * tw).max(20.0), 6.0)
        } else {
            Rect::new(r.x + 4.0, bar_y, r.w - 8.0, 8.0)
        };
        now_playing(cx, Rect::new(r.x, y, r.w, if low { (bar_y - 8.0 - y).max(14.0) } else { 60.0 }), s, false);
        progress_bar(bar, if dur > 0 { pos as f32 / dur as f32 } else { 0.0 }, cx.track(), if can { cx.accent() } else { cx.muted() });
        if dur > 0 {
            let kx = bar.x + bar.w * (pos as f32 / dur as f32);
            circle(kx, bar.y + bar.h / 2.0, if low { 5.5 } else { 8.0 }, cx.fg());
        }
        let (ts, ty) = if low { (10.5, bar_y + 7.0) } else { (13.0, bar_y + 26.0) };
        let (tx, tw) = if low { (r.x, r.w) } else { (bar.x, bar.w) };
        cx.fonts.draw_aligned(&left, tx, ty, tw / 2.0, ts, Align::Left, Weight::Bold, cx.fg());
        cx.fonts.draw_aligned(&right, tx + tw / 2.0, ty, tw / 2.0, ts, Align::Right, Weight::Regular, cx.muted());
        if can {
            self.hits.add(Rect::new(bar.x - 6.0, bar.y - 14.0, bar.w + 12.0, 36.0), SeekHit::Bar(bar));
        } else if !low {
            let why = if dur > 0 { "This player does not allow seeking" } else { "The length of this track is unknown" };
            cx.fonts.draw_aligned(why, r.x, bar_y + 46.0, r.w, 11.0, Align::Center, Weight::Regular, cx.muted());
        }
        let bh = if low { 24.0 } else { (r.bottom() - (bar_y + 58.0)).clamp(24.0, 40.0) };
        let by = r.bottom() - bh;
        let bw = (r.w - 3.0 * 6.0) / 4.0;
        let short = bw < 58.0;
        let skips = if short {
            [(-30_000, "-30"), (-10_000, "-10"), (10_000, "+10"), (30_000, "+30")]
        } else {
            [(-30_000, "-30s"), (-10_000, "-10s"), (10_000, "+10s"), (30_000, "+30s")]
        };
        for (i, (d, label)) in skips.iter().enumerate() {
            let rr = Rect::new(r.x + i as f32 * (bw + 6.0), by, bw, bh);
            button(cx, rr, label, false, can);
            if can {
                self.hits.add(rr, SeekHit::Skip(*d));
            }
        }
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        match self.hits.at(pos.x, pos.y)?.1 {
            SeekHit::Bar(bar) => {
                let f = bar_fraction(pos.x, bar.x, bar.w);
                Some(Action::with_args("dmedia.seek", json!({ "pos_ms": (f * self.dur as f32).round() as i64 })))
            }
            SeekHit::Skip(d) => Some(Action::with_args("dmedia.seek", json!({ "delta_ms": d }))),
        }
    }
}

// ---------------------------------------------------------------- modes

#[derive(Default)]
struct Modes {
    hits: Hits<&'static str>,
}

/// Label of the repeat mode.
fn repeat_label(mode: &str) -> &'static str {
    match mode {
        "list" => "Repeat: all",
        "track" => "Repeat: one",
        _ => "Repeat: off",
    }
}

impl WidgetImpl for Modes {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let (_, s) = match session(w) {
            Ok(x) => x,
            Err((m, e)) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let note = if r.w > 260.0 { str_of(s, "app") } else { "" };
        let y = r.y + heading(cx, r, w, "SHUFFLE AND REPEAT", note);
        let (cs, cr) = (s["can_shuffle"] == true, s["can_repeat"] == true);
        let shuffle = s["shuffle"] == true;
        let repeat = str_of(s, "repeat");
        let portrait = r.h > r.w * 0.9;
        let (a, b) = if portrait {
            let h = ((r.bottom() - y - 8.0) / 2.0).clamp(30.0, 70.0);
            (Rect::new(r.x, y + 4.0, r.w, h), Rect::new(r.x, y + h + 12.0, r.w, h))
        } else {
            let h = (r.bottom() - y - 4.0).clamp(30.0, 80.0);
            let wd = (r.w - 8.0) / 2.0;
            (Rect::new(r.x, y + 4.0, wd, h), Rect::new(r.x + wd + 8.0, y + 4.0, wd, h))
        };
        button(cx, a, if shuffle { "Shuffle: on" } else { "Shuffle: off" }, shuffle && cs, cs);
        button(cx, b, repeat_label(repeat), repeat != "none" && !repeat.is_empty() && cr, cr);
        if cs {
            self.hits.add(a, "shuffle");
        }
        if cr {
            self.hits.add(b, "repeat");
        }
        if !cs || !cr {
            let ytxt = b.bottom().max(a.bottom()) + 16.0;
            if ytxt < r.bottom() + 4.0 {
                let what = match (cs, cr) {
                    (false, false) => "shuffle or repeat",
                    (false, true) => "shuffle",
                    _ => "repeat",
                };
                cx.fonts.draw_aligned(&format!("{} does not support {what}", str_of(s, "app")), r.x, ytxt, r.w, 11.0, Align::Center, Weight::Regular, cx.muted());
            }
        }
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let (_, m) = self.hits.at(pos.x, pos.y)?;
        Some(Action::with_args("dmedia.mode", json!({ "mode": m })))
    }
}

// ---------------------------------------------------------------- sleep timer

#[derive(Clone, Copy, PartialEq)]
enum SleepHit {
    Minus,
    Plus,
    Start,
    Cancel,
}

#[derive(Default)]
struct Sleep {
    hits: Hits<SleepHit>,
    minutes: Option<f64>,
}

/// Minutes after a +/- tap: steps of 1 below 10 minutes, else 5; limited to 1..=360.
pub fn step_minutes(m: f64, up: bool) -> f64 {
    let step = if (up && m < 10.0) || (!up && m <= 10.0) { 1.0 } else { 5.0 };
    (if up { m + step } else { m - step }).clamp(1.0, 360.0)
}

/// `1500` seconds -> `25:00`.
fn mmss(s: f64) -> String {
    let s = s.max(0.0).round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

impl WidgetImpl for Sleep {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let st = match feed(w, "dmedia-sleep", HINT) {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let y = r.y + heading(cx, r, w, "SLEEP TIMER", "");
        let bh = ((r.bottom() - y) * 0.28).clamp(28.0, 44.0);
        let by = r.bottom() - bh;
        if st["active"] == true {
            let rem = st["remaining_s"].as_f64().unwrap_or(0.0);
            let total = st["total_s"].as_f64().unwrap_or(1.0).max(1.0);
            let mid = y + (by - y) / 2.0;
            cx.fonts.draw_fit(&mmss(rem), r.x + r.w / 2.0, mid + 4.0, (by - y) * 0.45, r.w, 0.5, Weight::Bold, cx.fg());
            let sub = if st["fading"] == true { "Fading out...".to_string() } else { format!("Pauses {}", str_of(st, "player")) };
            cx.fonts.draw_aligned(&sub, r.x, mid + 24.0, r.w, 12.0, Align::Center, Weight::Regular, cx.muted());
            progress_bar(Rect::new(r.x, by - 12.0, r.w, 5.0), (1.0 - rem / total) as f32, cx.track(), cx.accent());
            let b = Rect::new(r.x, by, r.w, bh);
            button(cx, b, "Cancel", false, true);
            self.hits.add(b, SleepHit::Cancel);
        } else {
            let minutes = self.minutes.unwrap_or_else(|| w.opt_f64("minutes", 30.0)).clamp(1.0, 360.0);
            self.minutes = Some(minutes);
            let explain = by - y >= 64.0;
            let mid = y + (by - y - if explain { 18.0 } else { 4.0 }) / 2.0;
            let size = ((by - y) * 0.4).clamp(18.0, 40.0);
            let sz = 34.0f32.min(by - y - 4.0).min(r.w * 0.26);
            let room = r.w - 2.0 * (sz + 6.0) - 8.0;
            let whole = format!("{} min", minutes as i64);
            if cx.fonts.width(&whole, size, Weight::Bold) <= room || room >= 90.0 {
                cx.fonts.draw_fit(&whole, r.x + r.w / 2.0, mid + size * 0.3, size, room, 0.5, Weight::Bold, cx.fg());
            } else {
                // the number, and the unit below it
                cx.fonts.draw_fit(&format!("{}", minutes as i64), r.x + r.w / 2.0, mid + 3.0, size, room, 0.5, Weight::Bold, cx.fg());
                cx.fonts.draw_fit("min", r.x + r.w / 2.0, mid + 14.0, 10.0, room, 0.5, Weight::Regular, cx.muted());
            }
            let m = Rect::new(r.x, mid - sz / 2.0, sz + 6.0, sz);
            let p = Rect::new(r.right() - sz - 6.0, mid - sz / 2.0, sz + 6.0, sz);
            button(cx, m, "-", false, true);
            button(cx, p, "+", false, true);
            self.hits.add(m, SleepHit::Minus);
            self.hits.add(p, SleepHit::Plus);
            let app = d_app(w);
            if explain {
                cx.fonts.draw_aligned(&format!("Fades {app} in the last 30 s, then pauses it"), r.x, by - 6.0, r.w, 11.0, Align::Center, Weight::Regular, cx.muted());
            }
            let b = Rect::new(r.x, by, r.w, bh);
            button(cx, b, "Start", true, true);
            self.hits.add(b, SleepHit::Start);
        }
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let cur = self.minutes.unwrap_or(30.0);
        match self.hits.at(pos.x, pos.y)?.1 {
            SleepHit::Minus => {
                self.minutes = Some(step_minutes(cur, false));
                None
            }
            SleepHit::Plus => {
                self.minutes = Some(step_minutes(cur, true));
                None
            }
            SleepHit::Start => Some(Action::with_args("dmedia.sleep", json!({ "op": "start", "minutes": cur }))),
            SleepHit::Cancel => Some(Action::with_args("dmedia.sleep", json!({ "op": "cancel" }))),
        }
    }
}

/// App name of the player the sleep timer would act on (or "the player").
fn d_app(w: &WidgetView) -> String {
    match feed(w, "dmedia", HINT) {
        Feed::Data(d) => pick_session(d, w.opt_str("player").unwrap_or(""))
            .map(|s| str_of(s, "app").to_string())
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| "the player".into()),
        Feed::Message(..) => "the player".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minute_steps() {
        assert_eq!(step_minutes(30.0, true), 35.0);
        assert_eq!(step_minutes(30.0, false), 25.0);
        assert_eq!(step_minutes(5.0, true), 6.0);
        assert_eq!(step_minutes(10.0, false), 9.0);
        assert_eq!(step_minutes(1.0, false), 1.0);
        assert_eq!(step_minutes(358.0, true), 360.0);
    }

    #[test]
    fn countdown_text() {
        assert_eq!(mmss(1500.0), "25:00");
        assert_eq!(mmss(59.4), "00:59");
        assert_eq!(mmss(3725.0), "1:02:05");
        assert_eq!(mmss(-3.0), "00:00");
    }

    #[test]
    fn repeat_labels() {
        assert_eq!(repeat_label("none"), "Repeat: off");
        assert_eq!(repeat_label("list"), "Repeat: all");
        assert_eq!(repeat_label("track"), "Repeat: one");
    }
}
