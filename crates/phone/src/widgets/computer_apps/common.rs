//! Shared drawing helpers and hit areas of the computer-apps widgets.

use macroquad::prelude::*;
use serde_json::Value;

use crate::core::layout::Rect;
use crate::ui::shapes::{circle, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, WidgetView};

/// What a tap on a drawn area does.
#[derive(Debug, Clone, PartialEq)]
pub enum Tap {
    /// Send this action to the agent.
    Act(Action),
    /// A widget-local effect named by the widget (next item, edit text, confirm...).
    Local(&'static str, usize),
}

/// Hit areas collected while drawing, tested from the top (last drawn first).
#[derive(Default)]
pub struct Hits(pub Vec<(Rect, Tap)>);

impl Hits {
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn add(&mut self, r: Rect, t: Tap) {
        self.0.push((r, t));
    }
    pub fn at(&self, x: f32, y: f32) -> Option<&Tap> {
        self.0.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, t)| t)
    }
}

pub fn text_mid(cx: &DrawCtx, text: &str, x: f32, mid: f32, size: f32, max_w: f32, weight: Weight, col: Color) {
    cx.fonts.draw_aligned(text, x, mid + size * 0.35, max_w, size, Align::Left, weight, col);
}

pub fn text_center(cx: &DrawCtx, text: &str, mid_x: f32, mid_y: f32, size: f32, max_w: f32, weight: Weight, col: Color) {
    cx.fonts.draw_aligned(text, mid_x - max_w / 2.0, mid_y + size * 0.35, max_w, size, Align::Center, weight, col);
}

/// Text shrunk to fit `max_w`, centred on `mid_x`, vertically around `mid_y`.
pub fn text_fit_center(cx: &DrawCtx, text: &str, mid_x: f32, mid_y: f32, max_size: f32, max_w: f32, weight: Weight, col: Color) {
    let size = cx.fonts.fit_size(text, max_size, max_w, weight);
    cx.fonts.draw_fit(text, mid_x, mid_y + size * 0.35, max_size, max_w, 0.5, weight, col);
}

pub fn text_right(cx: &DrawCtx, text: &str, right: f32, mid: f32, size: f32, max_w: f32, weight: Weight, col: Color) {
    cx.fonts.draw_aligned(text, right - max_w, mid + size * 0.35, max_w, size, Align::Right, weight, col);
}

/// A centred, wrapped message (states such as "Discord is not running").
pub fn message(cx: &DrawCtx, r: Rect, text: &str) {
    let size = if r.h < 40.0 { 12.0 } else { 14.0 };
    let lines = cx.fonts.wrap(text, size, r.w, Weight::Regular);
    let line_h = size * 1.3;
    let total = lines.len().min(((r.h / line_h) as usize).max(1)) as f32 * line_h;
    let mut y = r.y + (r.h - total) / 2.0 + size;
    for l in lines.iter().take(((r.h / line_h) as usize).max(1)) {
        cx.fonts.draw_aligned(l, r.x, y, r.w, size, Align::Center, Weight::Regular, cx.muted());
        y += line_h;
    }
}

/// Filled round-rect button with a centred label. Returns its rect for hit registration.
pub fn button(cx: &DrawCtx, r: Rect, label: &str, on: bool, enabled: bool) {
    let fill = if on { cx.accent() } else { cx.track() };
    rounded_rect(r, (r.h * 0.28).min(10.0), fill);
    let col = if !enabled {
        cx.muted()
    } else if on {
        Color::new(1.0, 1.0, 1.0, 1.0)
    } else {
        cx.fg()
    };
    let size = (r.h * 0.42).clamp(10.0, 16.0);
    text_center(cx, label, r.x + r.w / 2.0, r.y + r.h / 2.0, size, r.w - 6.0, Weight::Bold, col);
}

/// Coloured disc with the first letter of `name` (avatars are not loaded on the phone).
pub fn avatar(cx: &DrawCtx, x: f32, y: f32, rad: f32, name: &str) {
    let h = name.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(b)));
    let hue = (h % 360) as f32 / 360.0;
    let c = hsl(hue, 0.45, 0.42);
    circle(x, y, rad, c);
    let ch: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
    text_center(cx, &ch, x, y, rad * 1.1, rad * 2.0, Weight::Bold, Color::new(1.0, 1.0, 1.0, 1.0));
}

fn hsl(h: f32, s: f32, l: f32) -> Color {
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let f = |mut t: f32| {
        t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    Color::new(f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0), 1.0)
}

pub fn dot(x: f32, y: f32, rad: f32, col: Color) {
    circle(x, y, rad, col);
}

pub const C_GREEN: Color = Color::new(0.25, 0.78, 0.42, 1.0);
pub const C_RED: Color = Color::new(0.93, 0.27, 0.27, 1.0);
pub const C_AMBER: Color = Color::new(0.95, 0.68, 0.2, 1.0);
pub const C_BLUE: Color = Color::new(0.35, 0.4, 0.95, 1.0);
pub const C_WHITE: Color = Color::new(1.0, 1.0, 1.0, 1.0);

/// Data of the first feed of the widget whose id starts with `prefix`, when it is ok.
pub fn feed_data<'a>(w: &'a WidgetView, prefix: &str) -> Option<&'a Value> {
    w.feed_ids().iter().find(|i| i.as_str() == prefix || i.starts_with(&format!("{prefix}:"))).and_then(|i| w.feed(i)).filter(|f| f.ok).map(|f| &f.data)
}

/// Error text of the first feed that has failed.
pub fn feed_error(w: &WidgetView) -> Option<String> {
    w.feed_ids().iter().find_map(|i| w.feed(i).filter(|f| !f.ok).map(|f| f.error.clone().unwrap_or_else(|| "error".into())))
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
