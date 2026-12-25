//! `media`, `volume`, `spectrum` and `lyrics`.

use macroquad::prelude::*;
use crate::ui::pace;
use crate::ui::screen::{mouse_position};
use serde_json::{json, Value};

use super::capture;
use super::draw::*;
use super::model::*;
use crate::core::layout::Rect;
use crate::core::i18n::t;
use crate::ui::image::ImageFit;
use crate::ui::shapes::{color, progress_bar, rounded_rect};
use crate::ui::text::Weight;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("media", || Box::new(Media::default()));
    reg.register("lyrics", || Box::new(Lyrics::default()));
    reg.register("volume", || Box::new(VolumeW::default()));
    reg.register("spectrum", || Box::new(Spectrum::default()));
}

fn unsupported(cx: &DrawCtx, r: Rect, what: &str) {
    crate::ui::empty::draw(cx, r, what);
}

// ------------------------------------------------------------------ volume slider

/// Slider that follows a drag (while it holds the capture) and otherwise shows the feed value.
#[derive(Default)]
struct Slider {
    on: bool,
    value: f32,
    sent: f64,
    hold_until: f64,
}

impl Slider {
    /// Current `0..=1` value to show.
    fn shown(&self, feed: f32, time: f64) -> f32 {
        if self.on || time < self.hold_until {
            self.value
        } else {
            feed
        }
    }

    fn drive(&mut self, hit: Rect, vertical: bool, outer: Rect, w: &WidgetView) {
        let (mx, my) = mouse_position();
        if !self.on && pressed_in(hit, outer) {
            self.on = true;
            capture::begin();
        }
        if !self.on {
            return;
        }
        let (p, start, len) = if vertical { (my, hit.y, hit.h) } else { (mx, hit.x, hit.w) };
        self.value = slider_value(p, start, len, vertical);
        let released = !is_mouse_button_down(MouseButton::Left);
        if released || w.time - self.sent > 0.1 {
            self.sent = w.time;
            capture::push(w.page, &w.widget.id, "volume.set", json!({ "level": (self.value * 100.0).round() }));
        }
        if released {
            self.on = false;
            self.hold_until = w.time + 1.5;
            capture::end();
        }
    }
}

fn track(cx: &DrawCtx, r: Rect, vertical: bool, f: f32, muted: bool) {
    let fill = if muted { cx.muted() } else { cx.accent() };
    rounded_rect(r, if vertical { r.w / 2.0 } else { r.h / 2.0 }, cx.track());
    let f = f.clamp(0.0, 1.0);
    if vertical {
        let h = (r.h * f).max(r.w);
        rounded_rect(Rect::new(r.x, r.bottom() - h, r.w, h), r.w / 2.0, fill);
        circle_knob(r.x + r.w / 2.0, r.bottom() - h.max(r.w / 2.0) + 0.0, r.w * 0.85, cx);
    } else {
        let wd = (r.w * f).max(r.h);
        rounded_rect(Rect::new(r.x, r.y, wd, r.h), r.h / 2.0, fill);
        circle_knob(r.x + wd.max(r.h / 2.0) - r.h / 2.0 + r.h / 2.0, r.y + r.h / 2.0, r.h * 1.7, cx);
    }
}

fn circle_knob(x: f32, y: f32, d: f32, cx: &DrawCtx) {
    crate::ui::shapes::circle(x, y, d / 2.0, cx.fg());
}

#[derive(Default)]
struct VolumeW {
    slider: Slider,
}

struct VolLayout {
    vertical: bool,
    mute: Rect,
    hit: Rect,
    bar: Rect,
    label: Rect,
}

fn vol_layout(r: Rect) -> VolLayout {
    let vertical = r.h > r.w * 1.15;
    if vertical {
        // the bar is what is dragged: it gets most of a low tile
        let btn = (r.w * 0.7).min(52.0).min((r.h * 0.26).max(30.0));
        let mute = Rect::new(r.x + (r.w - btn) / 2.0, r.bottom() - btn, btn, btn);
        let label = Rect::new(r.x, r.y - 2.0, r.w, 20.0);
        let bar_w = (r.w * 0.3).clamp(14.0, 34.0).min((r.h * 0.17).max(14.0));
        let top = label.bottom() + bar_w * 0.4;
        let bar = Rect::new(r.x + (r.w - bar_w) / 2.0, top, bar_w, (mute.y - 9.0 - top).max(20.0));
        let hit = Rect::new(r.x, top - 8.0, r.w, bar.h + 16.0);
        VolLayout { vertical, mute, hit, bar, label }
    } else if r.w < 170.0 && r.h >= 64.0 {
        // too narrow for one row: the bar gets a row of its own
        let btn = (r.h * 0.44).min(48.0);
        let mute = Rect::new(r.x, r.y, btn, btn);
        let label = Rect::new(mute.right() + 6.0, r.y, r.right() - mute.right() - 6.0, btn);
        let bar_h = (r.h * 0.16).clamp(12.0, 22.0);
        let rest = r.bottom() - mute.bottom();
        let knob = bar_h * 0.35;
        let bar = Rect::new(r.x + knob, mute.bottom() + (rest - bar_h) / 2.0, r.w - 2.0 * knob, bar_h);
        let hit = Rect::new(r.x - 4.0, mute.bottom() + 4.0, r.w + 8.0, rest);
        VolLayout { vertical, mute, hit, bar, label }
    } else {
        let btn = (r.h * 0.7).min(r.w * 0.2).min(52.0);
        let mute = Rect::new(r.x, r.y + (r.h - btn) / 2.0, btn, btn);
        let label = Rect::new(r.right() - 40.0, r.y, 40.0, r.h);
        let bx = mute.right() + 10.0;
        let bar_h = (r.h * 0.22).clamp(10.0, 24.0);
        let bar = Rect::new(bx, r.y + (r.h - bar_h) / 2.0, (label.x - 8.0 - bx).max(20.0), bar_h);
        let hit = Rect::new(bx - 6.0, r.y, bar.w + 12.0, r.h);
        VolLayout { vertical, mute, hit, bar, label }
    }
}

impl WidgetImpl for VolumeW {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let Some((d, _)) = feed(w, "volume") else {
            return unsupported(cx, r, "waiting for volume...");
        };
        if d["supported"] == json!(false) {
            return unsupported(cx, r, "volume: Windows only");
        }
        let l = vol_layout(r);
        let muted = d["muted"].as_bool().unwrap_or(false);
        self.slider.drive(l.hit, l.vertical, rect, w);
        let f = self.slider.shown(d["level"].as_f64().unwrap_or(0.0) as f32 / 100.0, w.time);
        track(cx, l.bar, l.vertical, f, muted);
        let c = l.mute;
        round_button(c.x + c.w / 2.0, c.y + c.h / 2.0, c.w / 2.0, cx.track());
        speaker_icon(c.x + c.w / 2.0, c.y + c.h / 2.0, c.w * 0.55, muted, f, cx.fg());
        let txt = if muted { "mute".to_string() } else { format!("{}%", (f * 100.0).round()) };
        let size = if l.vertical { 15.0 } else { (l.label.w * 0.36).clamp(15.0, 24.0) };
        text_center(cx, &txt, l.label.x + l.label.w / 2.0, l.label.y + l.label.h / 2.0, size, l.label.w, Weight::Bold, cx.fg());
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        // the same inset as `DrawCtx::inner`
        let pad = (rect.h.min(rect.w) * 0.1).clamp(5.0, 14.0);
        let l = vol_layout(Rect::new(rect.x + pad, rect.y + pad, rect.w - 2.0 * pad, rect.h - 2.0 * pad));
        l.mute.contains(pos.x, pos.y).then(|| Action::new("volume.mute"))
    }
}

// ------------------------------------------------------------------ media

#[derive(Default)]
struct Media {
    pos: PosTracker,
    art_key: String,
    has_art: bool,
    slider: Slider,
}

struct MediaLayout {
    art: Rect,
    title: f32,
    artist: f32,
    text_x: f32,
    text_w: f32,
    bar: Rect,
    time_y: f32,
    prev: (f32, f32),
    play: (f32, f32),
    next: (f32, f32),
    /// Ten seconds back and forward.
    skip: Option<[(f32, f32); 2]>,
    btn: f32,
    vol: Option<Rect>,
    mute: Option<(f32, f32)>,
    align_center: bool,
}

fn media_layout(r: Rect, show_vol: bool, center: bool, skip: bool) -> MediaLayout {
    let vol = show_vol && r.h >= 112.0 && r.w >= 100.0;
    let content = Rect::new(r.x, r.y, r.w, r.h - if vol { 40.0 } else { 0.0 });
    let wide = content.w > content.h * 1.2;
    let size = if wide { (content.w * 0.40).min(content.h) } else { (content.h * 0.38).min(content.w) };
    let (art, body) = if wide {
        let art = Rect::new(r.x, r.y + (content.h-size)/2.0, size, size);
        (art, Rect::new(art.right()+14.0, r.y, (r.w-size-14.0).max(1.0), content.h))
    } else {
        let art = Rect::new(r.x + (r.w-size)/2.0, r.y, size, size);
        (art, Rect::new(r.x, art.bottom()+6.0, r.w, (content.h-size-6.0).max(1.0)))
    };
    // five buttons need more width than three
    let skip = skip && body.w >= 110.0;
    let btn = (body.h * 0.24).min(body.w * if skip { 0.17 } else { 0.22 }).clamp(12.0, 42.0);
    let ctrl_y = body.bottom() - btn * 0.68;
    let cxm = body.x + body.w / 2.0;
    let step = (btn * 1.35).min(body.w * 0.215);
    let spacing = if skip { step * 1.95 } else { (btn * 1.65).min(body.w * 0.34) };
    MediaLayout {
        art,
        title: body.y + body.h * 0.10,
        artist: body.y + body.h * 0.25,
        text_x: body.x,
        text_w: body.w,
        bar: Rect::new(body.x, body.y + body.h * 0.405, body.w, 4.0),
        time_y: body.y + body.h * 0.53,
        prev: (cxm - spacing, ctrl_y),
        play: (cxm, ctrl_y),
        next: (cxm + spacing, ctrl_y),
        skip: skip.then_some([(cxm - step, ctrl_y), (cxm + step, ctrl_y)]),
        btn,
        vol: vol.then(|| Rect::new(r.x + 40.0, r.bottom() - 18.0, r.w - 88.0, 6.0)),
        mute: vol.then_some((r.x + 14.0, r.bottom() - 15.0)),
        align_center: center,
    }
}

/// A sleeve and vinyl record for an idle player. No fake transport controls.
fn idle_player(cx: &DrawCtx, r: Rect) {
    use crate::ui::shapes::{circle, ring};
    let x = r.x + r.w * 0.5;
    let y = r.y + r.h * 0.5;
    let side = (r.h * 0.45).min(r.w * 0.45).min(120.0);
    let title = (r.h * 0.108).clamp(11.0, 21.0);
    if r.h < 76.0 || r.w < 95.0 {
        cx.fonts.draw_fit(t("p.media.idle"), x, y + title * 0.35, title, r.w, 0.5, Weight::Bold, cx.muted());
        return;
    }
    let cy = y - side * 0.32;
    let vinyl = x + side * 0.29;
    circle(vinyl, cy, side * 0.48, color([12, 14, 22]));
    for i in 0..5 {
        ring(vinyl, cy, side * (0.25 + i as f32 * 0.05), 0.8, color([44, 46, 62]));
    }
    circle(vinyl, cy, side * 0.19, cx.accent());
    circle(vinyl, cy, side * 0.045, color(cx.pal.bg));
    let cover = Rect::new(x - side * 0.77, cy - side * 0.5, side, side);
    crate::ui::style::gradient_rounded(cover, side * 0.14, cx.pal.accent, cx.pal.tint, 1.0);
    let mid = cover.x + side * 0.5;
    for (i, amp) in [0.15, 0.31, 0.46, 0.24, 0.58, 0.35, 0.21].iter().enumerate() {
        let h = amp * side;
        let x = mid + (i as f32 - 3.0) * side * 0.095;
        rounded_rect(Rect::new(x - side * 0.028, cy - h * 0.5, side * 0.056, h), side * 0.028, WHITE);
    }
    let base = cy + side * 0.57 + title * 1.2;
    cx.fonts.draw_fit(t("p.media.idle"), x, base, title, r.w, 0.5, Weight::Bold, cx.fg());
    if r.h >= 104.0 {
        cx.fonts.draw_fit(t("p.media.hint"), x, base + title * 1.1, title * 0.72, r.w, 0.5, Weight::Regular, cx.muted());
    }
}

impl Media {
    fn volume_row(&mut self, cx: &DrawCtx, rect: Rect, w: &WidgetView, l: &MediaLayout) {
        if let (Some(v), Some((mx, my)), Some((vd, _))) = (l.vol, l.mute, feed(w, "volume")) {
            let muted = vd["muted"].as_bool().unwrap_or(false);
            self.slider.drive(Rect::new(v.x - 4.0, v.y - 14.0, v.w + 8.0, v.h + 28.0), false, rect, w);
            let f = self.slider.shown(vd["level"].as_f64().unwrap_or(0.0) as f32 / 100.0, w.time);
            crate::ui::icons::draw(if muted { "volume-off" } else { "volume" }, mx, my, 21.0, cx.fg());
            track(cx, v, false, f, muted);
            text_center(cx, &format!("{:.0}%", f * 100.0), v.right()+28.0, my, 12.0, 39.0, Weight::Bold, cx.muted());
        }
    }
}

fn media_volume(w: &WidgetView) -> bool {
    w.opt_bool("showVolume", true) && feed(w, "volume").is_some_and(|(v, _)| v["supported"] != false)
}

impl WidgetImpl for Media {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let Some((m, rev)) = feed(w, "media") else {
            return unsupported(cx, r, "waiting for media...");
        };
        if m["supported"] == json!(false) {
            return unsupported(cx, r, "media: Windows only");
        }
        let l = media_layout(r, media_volume(w), w.opt_str("align") == Some("center"), w.opt_bool("skipButtons", false));
        self.volume_row(cx, rect, w, &l);
        if m["active"] != true {
            let content = Rect::new(r.x, r.y, r.w, r.h - if l.vol.is_some() {40.0} else {0.0});
            return idle_player(cx, content);
        }
        // cover art
        if let Some((a, _)) = feed(w, "media-art") {
            let key = m["key"].as_str().unwrap_or("");
            if a["key"].as_str() == Some(key) && self.art_key != key {
                self.art_key = key.to_string();
                self.has_art = a["jpeg"].as_str().is_some_and(|j| cx.images.insert_bytes("media-art", &b64_decode(j)));
            }
        }
        rounded_rect(l.art, 8.0, cx.track());
        if self.has_art && m["key"].as_str() == Some(self.art_key.as_str()) {
            let fit = if w.opt_str("artworkFit") == Some("fit") { ImageFit::Contain } else { ImageFit::Cover };
            cx.images.draw("media-art", l.art, fit, WHITE);
        } else {
            cx.fonts.draw_icon("♪", l.art.x + l.art.w / 2.0, l.art.y + l.art.h / 2.0, l.art.h * 0.4, cx.muted());
        }
        let anchor = |txt: &str, size: f32, weight: Weight| {
            let wd = cx.fonts.width(txt, size, weight).min(l.text_w);
            if l.align_center { l.text_x + (l.text_w - wd) / 2.0 } else { l.text_x }
        };
        let title = m["title"].as_str().unwrap_or("");
        let artist = m["artist"].as_str().unwrap_or("");
        let tsize = (l.btn * 0.60).clamp(9.0, 22.0);
        text_mid(cx, title, anchor(title, tsize, Weight::Bold), l.title, tsize, l.text_w, Weight::Bold, cx.fg());
        let sub = if artist.is_empty() { m["app"].as_str().unwrap_or("") } else { artist };
        text_mid(cx, sub, anchor(sub, tsize * 0.75, Weight::Regular), l.artist, tsize * 0.75, l.text_w, Weight::Regular, cx.muted());
        // progress
        let playing = m["status"] == json!("playing");
        let dur = m["dur_ms"].as_i64();
        let pos = self.pos.at(rev, m["pos_ms"].as_i64(), playing, w.time);
        if let (Some(p), Some(d)) = (pos, dur.filter(|d| *d > 0 && l.btn > 21.0)) {
            progress_bar(l.bar, p as f32 / d as f32, cx.track(), cx.accent());
            let small = (tsize * 0.62).max(10.0);
            text_mid(cx, &mmss(p), l.bar.x, l.time_y, small, 60.0, Weight::Regular, cx.muted());
            let e = mmss(d);
            let ew = cx.fonts.width(&e, small, Weight::Regular);
            text_mid(cx, &e, l.bar.right() - ew, l.time_y, small, 60.0, Weight::Regular, cx.muted());
        }
        // transport
        let fg = cx.fg();
        skip_icon(l.prev.0, l.prev.1, l.btn * 0.55, false, fg);
        skip_icon(l.next.0, l.next.1, l.btn * 0.55, true, fg);
        if let Some(at) = l.skip {
            for ((x, y), text) in at.into_iter().zip(["-10", "+10"]) {
                cx.fonts.draw_fit(text, x, y + l.btn * 0.16, l.btn * 0.46, l.btn, 0.5, Weight::Bold, cx.muted());
            }
        }
        round_button(l.play.0, l.play.1, l.btn * 0.62, cx.accent());
        if playing {
            pause_icon(l.play.0, l.play.1, l.btn * 0.5, color(w.pal.bg));
        } else {
            play_icon(l.play.0, l.play.1, l.btn * 0.5, color(w.pal.bg));
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        let (media, _) = feed(cx.view, "media")?;
        if media["supported"] == false { return None; }
        let r = rect.inset((rect.h.min(rect.w) * 0.1).clamp(5.0, 14.0));
        let l = media_layout(r, media_volume(cx.view), false, cx.view.opt_bool("skipButtons", false));
        if l.mute.is_some_and(|m| (pos.x - m.0).hypot(pos.y - m.1) <= 20.0) {
            return Some(Action::new("volume.mute"));
        }
        if media["active"] != true { return None; }
        let nearest = l.skip.map_or(l.next.0, |s| s[1].0) - l.play.0;
        let hit = |c: (f32, f32)| (pos.x - c.0).hypot(pos.y - c.1) <= (l.btn * 0.79).min(nearest * 0.5);
        if let Some([back, forward]) = l.skip {
            if hit(back) || hit(forward) {
                let ms = if hit(back) { -10_000 } else { 10_000 };
                return Some(Action::with_args("dmedia.seek", json!({ "delta_ms": ms })));
            }
        }
        if hit(l.play) {
            Some(Action::with_args("media.control", json!({ "op": "play_pause" })))
        } else if hit(l.prev) {
            Some(Action::with_args("media.control", json!({ "op": "prev" })))
        } else if hit(l.next) {
            Some(Action::with_args("media.control", json!({ "op": "next" })))
        } else {
            None
        }
    }
}

// ------------------------------------------------------------------ lyrics

#[derive(Default)]
struct Lyrics {
    pos: PosTracker,
}

impl WidgetImpl for Lyrics {
    /// No song, or a song without words; while they are looked up the widget stays.
    fn hidden(&mut self, w: &WidgetView) -> bool {
        let none = |v: &Value| v.as_array().is_none_or(Vec::is_empty);
        feed(w, "media").is_some_and(|(m, _)| {
            m["active"] != json!(true) || feed_prefixed(w, "lyrics:").is_some_and(|(l, _)| none(&l["synced"]) && none(&l["plain"]))
        })
    }

    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let Some((m, rev)) = feed(w, "media") else {
            return unsupported(cx, r, "waiting for media...");
        };
        if m["supported"] == json!(false) {
            return unsupported(cx, r, "lyrics: Windows only");
        }
        let title = w.opt_str("title").unwrap_or("");
        let mut top = r.y;
        if !title.is_empty() {
            text_mid(cx, title, r.x, r.y + 9.0, 13.0, r.w, Weight::Bold, cx.muted());
            top += 22.0;
        }
        let area = Rect::new(r.x, top, r.w, r.bottom() - top);
        if !w.opt_bool("lookup", false) {
            return unsupported(cx, area, "Turn on the LRCLIB lookup in the widget settings");
        }
        if m["active"] != json!(true) {
            return unsupported(cx, area, "Nothing is playing");
        }
        let Some((l, _)) = feed_prefixed(w, "lyrics:") else {
            return unsupported(cx, area, "Looking for lyrics...");
        };
        let synced: Vec<(i64, String)> = l["synced"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| Some((x[0].as_i64()?, x[1].as_str()?.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        let plain: Vec<&str> = l["plain"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let size = (area.h / 7.0).clamp(13.0, 24.0);
        let lh = size * 1.5;
        if !synced.is_empty() {
            let playing = m["status"] == json!("playing");
            let pos = self.pos.at(rev, m["pos_ms"].as_i64(), playing, w.time).unwrap_or(0);
            let app = m["app"].as_str().unwrap_or("");
            let lines: Vec<String> = w.widget.options.get("playerOffsets").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
            let off = player_offset(&lines, app).unwrap_or(w.opt_f64("offset", 0.0) as i64);
            let cur = current_line(&synced, pos, off);
            let rows = ((area.h / lh) as i32).max(1);
            let mid_row = rows / 2;
            let ci = cur.map_or(-1, |c| c as i32);
            for row in 0..rows {
                let idx = ci + row - mid_row;
                if idx < 0 || idx as usize >= synced.len() {
                    continue;
                }
                let y = area.y + (row as f32 + 0.5) * lh;
                let on = idx == ci;
                let (sz, wt, col) = if on { (size * 1.1, Weight::Bold, cx.fg()) } else { (size * 0.85, Weight::Regular, cx.muted()) };
                let txt = &synced[idx as usize].1;
                let txt = if txt.is_empty() { "♪" } else { txt };
                text_center(cx, txt, area.x + area.w / 2.0, y, sz, area.w, wt, col);
            }
        } else if w.opt_bool("plain", true) && plain.iter().any(|p| !p.is_empty()) {
            let rows = ((area.h / lh) as usize).max(1);
            for (i, t) in plain.iter().take(rows).enumerate() {
                text_center(cx, t, area.x + area.w / 2.0, area.y + (i as f32 + 0.5) * lh, size * 0.85, area.w, Weight::Regular, cx.fg());
            }
        } else {
            let msg = if l["instrumental"] == json!(true) { "Instrumental" } else { "No lyrics found" };
            unsupported(cx, area, msg);
        }
    }
}

// ------------------------------------------------------------------ spectrum

#[derive(Default)]
struct Spectrum {
    player: SpectrumPlayer,
}

fn bar_color(style: &str, f: f32, single: Color, accent: Color) -> Color {
    match style {
        "fire" => lerp(color([0xe0, 0x2a, 0x1a]), color([0xff, 0xe0, 0x40]), f),
        "ice" => lerp(color([0x20, 0x60, 0xff]), color([0xe8, 0xff, 0xff]), f),
        "single" => single,
        "album" => accent,
        _ => {
            if f < 0.6 {
                color([0x3d, 0xd6, 0x68])
            } else if f < 0.85 {
                color([0xf2, 0xc9, 0x3b])
            } else {
                color([0xf0, 0x4a, 0x3a])
            }
        }
    }
}

impl WidgetImpl for Spectrum {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let Some((d, rev)) = feed_prefixed(w, "spectrum:") else {
            return unsupported(cx, r, "waiting for audio...");
        };
        if d["supported"] == json!(false) {
            return unsupported(cx, r, "spectrum: Windows only");
        }
        let frames: Vec<Vec<u8>> = d["frames"]
            .as_array()
            .map(|a| a.iter().map(|f| f.as_array().map(|v| v.iter().map(|x| x.as_u64().unwrap_or(0) as u8).collect()).unwrap_or_default()).collect())
            .unwrap_or_default();
        self.player.feed(rev, &frames);
        let fall = match w.opt_str("falloff") {
            Some("slow") => 0.8,
            Some("fast") => 3.5,
            _ => 1.6,
        };
        self.player.step(w.time, d["fps"].as_f64().unwrap_or(20.0), fall);
        if self.player.moving() {
            pace::want(25.0);
        }
        let mut area = r;
        let title = w.opt_str("title").unwrap_or("");
        if !title.is_empty() {
            text_mid(cx, title, r.x, r.y + 8.0, 13.0, r.w, Weight::Bold, cx.muted());
            area = Rect::new(r.x, r.y + 20.0, r.w, r.h - 20.0);
        }
        let n = self.player.level.len();
        if n == 0 {
            return;
        }
        let style = w.opt_str("style").unwrap_or("classic");
        let single = hex(w.opt_str("color").unwrap_or("#2dd4bf")).unwrap_or(cx.accent());
        let seg = w.opt_bool("segments", true);
        let peaks = w.opt_bool("peaks", true);
        let gap = (area.w / n as f32 * 0.18).clamp(1.0, 6.0);
        let bw = (area.w - gap * (n as f32 - 1.0)) / n as f32;
        let seg_h = (area.h / 16.0).clamp(4.0, 14.0);
        let nseg = (area.h / seg_h).floor().max(1.0);
        for i in 0..n {
            let x = area.x + i as f32 * (bw + gap);
            let lv = self.player.level[i].clamp(0.0, 1.0);
            if seg {
                let lit = ((lv * nseg).round() as i32).max(1);
                for s in 0..lit {
                    let f = s as f32 / nseg;
                    let y = area.bottom() - (s as f32 + 1.0) * seg_h;
                    rounded_rect(Rect::new(x, y + 1.0, bw, seg_h - 2.0), 2.0, bar_color(style, f, single, cx.accent()));
                }
            } else {
                let h = area.h * lv;
                rounded_rect(Rect::new(x, area.bottom() - h, bw, h), 2.0, bar_color(style, lv, single, cx.accent()));
            }
            if peaks && self.player.peak[i] > 0.02 {
                let y = area.bottom() - self.player.peak[i].clamp(0.0, 1.0) * (area.h - 3.0) - 3.0;
                rounded_rect(Rect::new(x, y, bw, 3.0), 1.0, cx.fg());
            }
        }
    }
}
