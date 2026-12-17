//! `jellyfin` and `camera`.

use macroquad::prelude::{Vec2, WHITE};
use serde_json::Value;

use super::util::*;
use crate::core::layout::Rect;
use crate::ui::image::ImageFit;
use crate::ui::shapes::{progress_bar, rounded_rect, with_alpha};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("jellyfin", || Box::new(Jellyfin));
    reg.register("camera", || Box::new(Camera::default()));
}

// ---------------------------------------------------------------- jellyfin

struct Jellyfin;

fn poster(cx: &mut DrawCtx, d: &Value, id: &str, r: Rect) {
    rounded_rect(r, 5.0, cx.track());
    let key = format!("jf:{id}");
    if !cx.images.contains(&key) {
        if let Some(bytes) = d["posters"][id].as_str().and_then(base64_decode) {
            cx.images.insert_bytes(&key, &bytes);
        }
    }
    cx.images.draw(&key, r, ImageFit::Cover, WHITE);
}

fn poster_row(cx: &mut DrawCtx, d: &Value, items: &Value, label: &str, r: Rect, limit: usize) {
    let arr = items.as_array().cloned().unwrap_or_default();
    if arr.is_empty() || r.h < 30.0 {
        return;
    }
    cx.fonts.draw_aligned(label, r.x, r.y + 11.0, r.w, 11.0, Align::Left, Weight::Bold, cx.muted());
    let ph = (r.h - 16.0).max(10.0);
    let pw = ph * 0.667;
    let mut x = r.x;
    for it in arr.iter().take(limit) {
        if x + pw > r.right() + 0.5 {
            break;
        }
        let pr = Rect::new(x, r.y + 16.0, pw, ph);
        poster(cx, d, str_of(it, "id"), pr);
        if it["progress"].as_f64().unwrap_or(0.0) > 0.0 {
            progress_bar(Rect::new(pr.x + 3.0, pr.bottom() - 6.0, pr.w - 6.0, 3.0), it["progress"].as_f64().unwrap_or(0.0) as f32, with_alpha([0, 0, 0], 0.5), cx.accent());
        }
        x += pw + 6.0;
    }
    // names next to the posters when there is room
    if x + 60.0 < r.right() {
        if let Some(first) = arr.first() {
            let text = if str_of(first, "series").is_empty() { str_of(first, "name").to_string() } else { format!("{} - {}", str_of(first, "series"), str_of(first, "name")) };
            cx.fonts.draw_aligned(&text, x, r.y + 34.0, r.right() - x, 12.0, Align::Left, Weight::Bold, cx.fg());
        }
    }
}

impl WidgetImpl for Jellyfin {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let d = match feed(w, "Set the server address and an API key secret") {
            Feed::Data(d) => d.clone(),
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let limit = w.opt_f64("limit", 8.0).clamp(1.0, 12.0) as usize;
        let mut y = r.y + title_row(cx, r, "JELLYFIN", "");
        if w.opt_bool("playing", true) {
            let playing = d["playing"].as_array().cloned().unwrap_or_default();
            if playing.is_empty() {
                cx.fonts.draw_aligned("Nothing is playing", r.x, y + 12.0, r.w, 12.0, Align::Left, Weight::Regular, cx.muted());
                y += 20.0;
            }
            for p in playing.iter().take(2) {
                let name = if str_of(p, "series").is_empty() { str_of(p, "name").to_string() } else { format!("{} - {}", str_of(p, "series"), str_of(p, "name")) };
                let icon = if p["paused"].as_bool() == Some(true) { "||" } else { ">" };
                cx.fonts.draw_aligned(&format!("{icon} {name}"), r.x, y + 13.0, r.w, 13.0, Align::Left, Weight::Bold, cx.fg());
                cx.fonts.draw_aligned(&format!("{} on {}", str_of(p, "user"), str_of(p, "device")), r.x, y + 26.0, r.w, 11.0, Align::Left, Weight::Regular, cx.muted());
                progress_bar(Rect::new(r.x, y + 32.0, r.w, 4.0), p["progress"].as_f64().unwrap_or(0.0) as f32, cx.track(), cx.accent());
                y += 42.0;
            }
        }
        let rows: Vec<(&str, &str)> = [("resume", "CONTINUE WATCHING"), ("latest", "LATEST")]
            .into_iter()
            .filter(|(k, _)| w.opt_bool(k, true) && d[*k].as_array().is_some_and(|a| !a.is_empty()))
            .collect();
        if rows.is_empty() {
            return;
        }
        let each = ((r.bottom() - y) / rows.len() as f32).min(150.0);
        for (i, (k, label)) in rows.iter().enumerate() {
            poster_row(cx, &d, &d[*k], label, Rect::new(r.x, y + i as f32 * each, r.w, each - 4.0), limit);
        }
    }
}

// ---------------------------------------------------------------- camera

#[derive(Default)]
struct Camera {
    key: String,
    big: bool,
}

impl WidgetImpl for Camera {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let d = match feed(w, "Set the camera's snapshot or MJPEG address") {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let rev = w.first_feed().map_or(0, |f| f.rev);
        let key = format!("cam:{}:{rev}", w.widget.id);
        if key != self.key {
            self.key = key.clone();
            if !cx.images.contains(&key) {
                let bytes = d["jpeg"].as_str().and_then(base64_decode).unwrap_or_default();
                cx.images.insert_bytes(&key, &bytes);
            }
        }
        let contain = self.big || w.opt_str("fit") == Some("contain");
        let fit = if contain { ImageFit::Contain } else { ImageFit::Cover };
        if !cx.images.draw(&key, rect, fit, WHITE) {
            return message(cx, rect, "The picture could not be shown", true);
        }
        let caption = w.opt_str("caption").unwrap_or("").trim();
        if !caption.is_empty() {
            let bar = Rect::new(rect.x, rect.bottom() - 24.0, rect.w, 24.0);
            macroquad::prelude::draw_rectangle(bar.x, bar.y, bar.w, bar.h, with_alpha([0, 0, 0], 0.55));
            cx.fonts.draw_aligned(caption, bar.x + 8.0, bar.y + 16.0, bar.w - 16.0, 12.0, Align::Left, Weight::Regular, WHITE);
        }
    }

    /// "Tap to enlarge": toggles between filling the card and showing the whole picture.
    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, _pos: Vec2) -> Option<Action> {
        if cx.view.opt_bool("enlarge", false) {
            self.big = !self.big;
        }
        None
    }
}
