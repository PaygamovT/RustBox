//! `soundboard` and `radio`: buttons that make the PC play a sound file / a radio stream.

use macroquad::prelude::Vec2;
use serde_json::json;

use super::common::*;
use crate::core::layout::Rect;
use crate::ui::shapes::{rounded_rect, with_alpha};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, SwipeDir, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("soundboard", || Box::new(Soundboard::default()));
    reg.register("radio", || Box::new(Radio::default()));
}

// ---------------------------------------------------------------- soundboard

#[derive(Clone)]
enum SHit {
    Play(String),
    Stop,
}

#[derive(Default)]
struct Soundboard {
    hits: Hits<SHit>,
    scroll: Scroll,
    visible: usize,
}

impl WidgetImpl for Soundboard {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let d = match feed(w, "soundboard", "Set the sound folder in the widget options") {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let sounds = d["sounds"].as_array().cloned().unwrap_or_default();
        let playing = d["playing"].as_str().unwrap_or("");
        let y = r.y + heading(cx, r, w, "SOUNDBOARD", if playing.is_empty() { "" } else { "tap the lit key to stop" });
        if sounds.is_empty() {
            return message(cx, rect, "No sound files in the folder (mp3, wav, ogg, flac, m4a)", false);
        }
        let cols = grid_cols(sounds.len(), r.w, 110.0);
        let gap = 6.0;
        let bw = (r.w - gap * (cols as f32 - 1.0)) / cols as f32;
        let area_h = r.bottom() - y - if d["error"].is_string() { 16.0 } else { 0.0 };
        let bh = (area_h / 3.0).clamp(34.0, 54.0);
        let rows_visible = (((area_h + gap) / (bh + gap)) as usize).max(1);
        self.visible = rows_visible * cols;
        self.scroll.clamp(sounds.len().div_ceil(cols), rows_visible);
        for (slot, s) in sounds.iter().skip(self.scroll.first * cols).take(self.visible).enumerate() {
            let (c, rw) = (slot % cols, slot / cols);
            let rr = Rect::new(r.x + c as f32 * (bw + gap), y + rw as f32 * (bh + gap), bw, bh);
            let on = str_of(s, "file") == playing;
            button(cx, rr, str_of(s, "name"), on, true);
            self.hits.add(rr, if on { SHit::Stop } else { SHit::Play(str_of(s, "file").to_string()) });
        }
        if let Some(e) = d["error"].as_str() {
            cx.fonts.draw_aligned(e, r.x, r.bottom() - 2.0, r.w, 11.0, Align::Left, Weight::Regular, bad());
        }
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        match self.hits.at(pos.x, pos.y)?.1 {
            SHit::Play(f) => Some(Action::with_args("sound.play", json!({ "file": f }))),
            SHit::Stop => Some(Action::new("sound.stop")),
        }
    }

    fn on_swipe(&mut self, _cx: &mut TapCtx, _rect: Rect, _pos: Vec2, dir: SwipeDir) -> Option<Action> {
        self.scroll.swipe(dir, (self.visible / 2).max(1));
        None
    }
}

// ---------------------------------------------------------------- radio

/// Station name of an option line (`Name|url`, or the host of a bare url); `None` when the line has
/// no http(s) address. Mirrors the agent so the names match what it accepts.
pub fn station_name(line: &str) -> Option<String> {
    let (name, url) = line.split_once('|').map_or(("", line), |(n, u)| (n.trim(), u.trim()));
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = if let Some(v6) = host.strip_prefix('[') { v6.split(']').next().unwrap_or("") } else { host.split(':').next().unwrap_or("") };
    if host.is_empty() {
        return None;
    }
    Some(if name.is_empty() { host.to_string() } else { name.to_string() })
}

/// Stations of the widget in order, after the `ids` filter.
pub fn stations(w: &WidgetView) -> Vec<String> {
    let ids = option_lines(w, "ids");
    option_lines(w, "stations")
        .iter()
        .filter_map(|l| station_name(l))
        .filter(|n| ids.is_empty() || ids.iter().any(|i| i.eq_ignore_ascii_case(n)))
        .collect()
}

#[derive(Clone)]
enum RHit {
    Play(String),
    Stop,
    Step(i32),
}

#[derive(Default)]
struct Radio {
    hits: Hits<RHit>,
    scroll: Scroll,
    visible: usize,
    index: usize,
}

impl WidgetImpl for Radio {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let d = match feed(w, "radio", "Waiting for the agent") {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let list = stations(w);
        if list.is_empty() {
            return message(cx, rect, "Add stations in the widget options ('Name|stream url' per line)", false);
        }
        let r = cx.inner(rect);
        let playing = d["playing"].as_str().unwrap_or("");
        let status = str_of(d, "status");
        let y = r.y + heading(cx, r, w, "INTERNET RADIO", "");
        let state_text = |name: &str| -> (String, bool) {
            if name != playing {
                return ("tap to play".into(), false);
            }
            match status {
                "connecting" => ("connecting...".into(), false),
                "playing" => ("playing".into(), false),
                "error" => (d["error"].as_str().unwrap_or("stream error").to_string(), true),
                _ => ("tap to play".into(), false),
            }
        };
        if w.opt_str("view") == Some("carousel") {
            self.index = self.index.min(list.len() - 1);
            let name = &list[self.index];
            let card = Rect::new(r.x + 34.0, y + 2.0, r.w - 68.0, r.bottom() - y - 4.0);
            let on = name == playing && matches!(status, "playing" | "connecting");
            rounded_rect(card, 12.0, if on { with_alpha(cx.pal.accent, 0.25) } else { cx.track() });
            cx.fonts.draw_fit(name, card.x + card.w / 2.0, card.y + card.h / 2.0, 22.0, card.w - 16.0, 0.5, Weight::Bold, cx.fg());
            let (t, err) = state_text(name);
            cx.fonts.draw_aligned(&t, card.x + 8.0, card.y + card.h / 2.0 + 22.0, card.w - 16.0, 12.0, Align::Center, Weight::Regular, if err { bad() } else { cx.muted() });
            cx.fonts.draw_aligned(&format!("{} / {}", self.index + 1, list.len()), card.x, card.bottom() - 8.0, card.w, 10.0, Align::Center, Weight::Regular, cx.muted());
            let (lb, rb) = (Rect::new(r.x, card.y, 30.0, card.h), Rect::new(r.right() - 30.0, card.y, 30.0, card.h));
            button(cx, lb, "<", false, list.len() > 1);
            button(cx, rb, ">", false, list.len() > 1);
            self.hits.add(lb, RHit::Step(-1));
            self.hits.add(rb, RHit::Step(1));
            self.hits.add(card, if on { RHit::Stop } else { RHit::Play(name.clone()) });
            return;
        }
        let cols = grid_cols(list.len(), r.w, 120.0);
        let gap = 6.0;
        let bw = (r.w - gap * (cols as f32 - 1.0)) / cols as f32;
        let area_h = r.bottom() - y;
        let bh = (area_h / 3.0).clamp(40.0, 60.0);
        let rows_visible = (((area_h + gap) / (bh + gap)) as usize).max(1);
        self.visible = rows_visible * cols;
        self.scroll.clamp(list.len().div_ceil(cols), rows_visible);
        for (slot, name) in list.iter().skip(self.scroll.first * cols).take(self.visible).enumerate() {
            let (c, rw) = (slot % cols, slot / cols);
            let rr = Rect::new(r.x + c as f32 * (bw + gap), y + rw as f32 * (bh + gap), bw, bh);
            let on = name == playing && matches!(status, "playing" | "connecting");
            button(cx, rr, name, on, true);
            let (t, err) = state_text(name);
            if name == playing || err {
                cx.fonts.draw_aligned(&t, rr.x + 4.0, rr.bottom() - 5.0, rr.w - 8.0, 10.0, Align::Center, Weight::Regular, if err { bad() } else { with_alpha(cx.pal.fg, 0.8) });
            }
            self.hits.add(rr, if on { RHit::Stop } else { RHit::Play(name.clone()) });
        }
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        match self.hits.at(pos.x, pos.y)?.1 {
            RHit::Play(n) => Some(Action::with_args("radio.play", json!({ "name": n }))),
            RHit::Stop => Some(Action::new("radio.stop")),
            RHit::Step(d) => {
                self.index = (self.index as i64 + i64::from(d)).max(0) as usize;
                None
            }
        }
    }

    fn on_swipe(&mut self, _cx: &mut TapCtx, _rect: Rect, _pos: Vec2, dir: SwipeDir) -> Option<Action> {
        self.scroll.swipe(dir, (self.visible / 2).max(1));
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn station_names_mirror_the_agent() {
        assert_eq!(station_name("Jazz|http://radio.example/jazz.mp3").as_deref(), Some("Jazz"));
        assert_eq!(station_name("https://x.example:8000/live").as_deref(), Some("x.example"));
        assert_eq!(station_name("|http://a.b/c").as_deref(), Some("a.b"));
        assert_eq!(station_name("bad|ftp://x"), None);
        assert_eq!(station_name("No url"), None);
        assert_eq!(station_name("http://"), None);
    }
}
