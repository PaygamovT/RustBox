//! Small drawing helpers of the media-input widgets.

use macroquad::prelude::*;
use crate::ui::screen::{screen_width, mouse_position};
use serde_json::Value;

use crate::core::layout::Rect;
use crate::ui::shapes::{circle, rounded_rect};
use crate::ui::text::Weight;
use crate::widgets::{DrawCtx, WidgetView};

/// `(data, rev)` of feed `id` when its last sample succeeded.
pub fn feed<'a>(w: &'a WidgetView, id: &str) -> Option<(&'a Value, u64)> {
    w.feed(id).filter(|f| f.ok).map(|f| (&f.data, f.rev))
}

/// Data of the first feed whose id starts with `prefix` (`lyrics:true`).
pub fn feed_prefixed<'a>(w: &'a WidgetView, prefix: &str) -> Option<(&'a Value, u64)> {
    w.feed_ids().iter().find(|i| i.starts_with(prefix)).and_then(|i| feed(w, i))
}

/// Text whose vertical middle is `mid`.
pub fn text_mid(cx: &DrawCtx, text: &str, x: f32, mid: f32, size: f32, max_w: f32, weight: Weight, col: Color) {
    cx.fonts.draw_aligned(text, x, mid + size * 0.35, max_w, size, crate::ui::text::Align::Left, weight, col);
}

pub fn text_center(cx: &DrawCtx, text: &str, cxp: f32, mid: f32, size: f32, max_w: f32, weight: Weight, col: Color) {
    cx.fonts.draw_aligned(text, cxp - max_w / 2.0, mid + size * 0.35, max_w, size, crate::ui::text::Align::Center, weight, col);
}

/// Pointer is inside `r` and `outer` (the whole widget) is fully on screen (not mid page swipe).
pub fn pressed_in(r: Rect, outer: Rect) -> bool {
    let (mx, my) = mouse_position();
    is_mouse_button_pressed(MouseButton::Left)
        && r.contains(mx, my)
        && outer.x >= -1.0
        && outer.right() <= screen_width() + 1.0
}

pub fn play_icon(cx: f32, cy: f32, s: f32, col: Color) {
    draw_triangle(vec2(cx - s * 0.35, cy - s * 0.5), vec2(cx - s * 0.35, cy + s * 0.5), vec2(cx + s * 0.55, cy), col);
}

pub fn pause_icon(cx: f32, cy: f32, s: f32, col: Color) {
    let w = s * 0.28;
    rounded_rect(Rect::new(cx - s * 0.4, cy - s * 0.5, w, s), 2.0, col);
    rounded_rect(Rect::new(cx + s * 0.4 - w, cy - s * 0.5, w, s), 2.0, col);
}

/// Skip icon: triangle plus bar; `next` points right.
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

/// Speaker icon with waves (or a slash when muted).
pub fn speaker_icon(cx: f32, cy: f32, s: f32, muted: bool, level: f32, col: Color) {
    draw_triangle(vec2(cx - s * 0.1, cy - s * 0.4), vec2(cx - s * 0.1, cy + s * 0.4), vec2(cx - s * 0.5, cy), col);
    rounded_rect(Rect::new(cx - s * 0.55, cy - s * 0.18, s * 0.28, s * 0.36), 1.0, col);
    if muted {
        crate::ui::shapes::line(cx + s * 0.05, cy - s * 0.3, cx + s * 0.55, cy + s * 0.3, 2.5, col);
        crate::ui::shapes::line(cx + s * 0.05, cy + s * 0.3, cx + s * 0.55, cy - s * 0.3, 2.5, col);
    } else {
        let waves = if level > 0.66 { 3 } else if level > 0.25 { 2 } else { 1 };
        for i in 0..waves {
            crate::ui::shapes::arc(cx + s * 0.05, cy, s * (0.25 + 0.2 * i as f32), 2.0, -0.7, 0.7, col);
        }
    }
}

/// Round button background; returns its rect.
pub fn round_button(cx: f32, cy: f32, rad: f32, fill: Color) -> Rect {
    circle(cx, cy, rad, fill);
    Rect::new(cx - rad, cy - rad, rad * 2.0, rad * 2.0)
}

/// `#rrggbb` as a colour.
pub fn hex(s: &str) -> Option<Color> {
    let s = s.strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(Color::from_rgba((v >> 16) as u8, (v >> 8) as u8, v as u8, 255))
}

pub fn lerp(a: Color, b: Color, t: f32) -> Color {
    Color::new(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colours() {
        assert!(hex("#2dd4bf").is_some());
        assert!(hex("2dd4bf").is_none());
        assert!(hex("#12").is_none());
    }
}
