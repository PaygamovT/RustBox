//! Small drawing helpers shared by the time widgets: hit regions, button glyphs, title text,
//! a progress ring and the full-widget alert overlay. (Needs a GL context to draw.)

use macroquad::prelude::*;
use serde_json::Value;

use crate::core::layout::Rect;
use crate::core::model::{mix, Rgb};
use crate::ui::pace;
use crate::ui::shapes::{arc, circle, color, line, rounded_rect};
use crate::ui::text::Weight;
use crate::widgets::{DrawCtx, WidgetView};

/// Regions registered while drawing, hit-tested on tap.
#[derive(Default)]
pub struct Hits(Vec<(Rect, usize)>);

impl Hits {
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn add(&mut self, r: Rect, id: usize) {
        self.0.push((r, id));
    }
    /// Topmost region containing the point (a little slop for fingers).
    pub fn at(&self, x: f32, y: f32) -> Option<usize> {
        self.0
            .iter()
            .rev()
            .find(|(r, _)| r.inset(-4.0).contains(x, y))
            .map(|(_, id)| *id)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Glyph {
    Play,
    Pause,
    Reset,
    Skip,
    Plus,
    Minus,
    Flag,
    Close,
    Prev,
    Next,
}

/// Paints `glyph` centred at `(cx, cy)` with half-size `s`.
pub fn glyph(g: Glyph, cx: f32, cy: f32, s: f32, col: Color) {
    let t = (s * 0.28).max(1.6);
    match g {
        Glyph::Play => draw_triangle(
            vec2(cx - s * 0.5, cy - s * 0.8),
            vec2(cx - s * 0.5, cy + s * 0.8),
            vec2(cx + s * 0.85, cy),
            col,
        ),
        Glyph::Pause => {
            draw_rectangle(cx - s * 0.7, cy - s * 0.75, s * 0.5, s * 1.5, col);
            draw_rectangle(cx + s * 0.2, cy - s * 0.75, s * 0.5, s * 1.5, col);
        }
        Glyph::Reset => {
            arc(cx, cy, s * 0.75, t, 0.6, 5.6, col);
            draw_triangle(
                vec2(cx + s * 1.05, cy - s * 0.15),
                vec2(cx + s * 0.35, cy - s * 0.35),
                vec2(cx + s * 0.95, cy - s * 0.95),
                col,
            );
        }
        Glyph::Skip => {
            draw_triangle(
                vec2(cx - s * 0.8, cy - s * 0.7),
                vec2(cx - s * 0.8, cy + s * 0.7),
                vec2(cx + s * 0.35, cy),
                col,
            );
            draw_rectangle(cx + s * 0.45, cy - s * 0.7, s * 0.3, s * 1.4, col);
        }
        Glyph::Plus => {
            line(cx - s * 0.8, cy, cx + s * 0.8, cy, t, col);
            line(cx, cy - s * 0.8, cx, cy + s * 0.8, t, col);
        }
        Glyph::Minus => line(cx - s * 0.8, cy, cx + s * 0.8, cy, t, col),
        Glyph::Flag => {
            line(cx - s * 0.6, cy - s * 0.85, cx - s * 0.6, cy + s * 0.85, t, col);
            draw_triangle(
                vec2(cx - s * 0.6, cy - s * 0.85),
                vec2(cx - s * 0.6, cy + s * 0.15),
                vec2(cx + s * 0.8, cy - s * 0.35),
                col,
            );
        }
        Glyph::Close => {
            line(cx - s * 0.6, cy - s * 0.6, cx + s * 0.6, cy + s * 0.6, t, col);
            line(cx - s * 0.6, cy + s * 0.6, cx + s * 0.6, cy - s * 0.6, t, col);
        }
        Glyph::Prev => {
            line(cx + s * 0.35, cy - s * 0.7, cx - s * 0.35, cy, t, col);
            line(cx - s * 0.35, cy, cx + s * 0.35, cy + s * 0.7, t, col);
        }
        Glyph::Next => {
            line(cx - s * 0.35, cy - s * 0.7, cx + s * 0.35, cy, t, col);
            line(cx + s * 0.35, cy, cx - s * 0.35, cy + s * 0.7, t, col);
        }
    }
}

/// Round button with a glyph; `main` uses the accent colour. Registers the hit region.
pub fn round_button(
    cx: &DrawCtx,
    hits: &mut Hits,
    id: usize,
    center: (f32, f32),
    radius: f32,
    g: Glyph,
    main: bool,
    accent: Color,
) {
    let (bg, fg) = if main {
        (accent, color(cx.pal.bg))
    } else {
        (cx.track(), cx.fg())
    };
    circle(center.0, center.1, radius, bg);
    glyph(g, center.0, center.1, radius * 0.45, fg);
    hits.add(
        Rect::new(center.0 - radius, center.1 - radius, radius * 2.0, radius * 2.0),
        id,
    );
}

/// Pill button with a text label.
pub fn chip(
    cx: &DrawCtx,
    hits: &mut Hits,
    id: usize,
    r: Rect,
    label: &str,
    size: f32,
    fill: Color,
    text: Color,
) {
    rounded_rect(r, r.h / 2.0, fill);
    let size = cx.fonts.fit_size(label, size, r.w - 8.0, Weight::Bold);
    let w = cx.fonts.width(label, size, Weight::Bold);
    cx.fonts.draw(
        label,
        r.x + (r.w - w) / 2.0,
        r.y + r.h / 2.0 + size * 0.35,
        size,
        Weight::Bold,
        text,
    );
    hits.add(r, id);
}

/// Widget title (muted, top-left); returns the baseline y and text size.
pub fn title(cx: &DrawCtx, r: Rect, text: &str) -> (f32, f32) {
    let ts = small(r);
    crate::ui::style::section_label(cx.fonts, &cx.pal, text, r.x, r.y + ts, ts, r.w, 0.0);
    (r.y + ts, ts)
}

/// Standard small text size for a widget rect.
pub fn small(r: Rect) -> f32 {
    (r.h * 0.12).clamp(9.0, 15.0)
}

/// Ring progress `0..=1` (clockwise from the top) in `col` over the track colour.
pub fn ring_progress(cx: &DrawCtx, c: (f32, f32), radius: f32, thick: f32, f: f32, col: Color) {
    arc(c.0, c.1, radius, thick, 0.0, std::f32::consts::TAU, cx.track());
    let f = f.clamp(0.0, 1.0);
    if f > 0.002 {
        let a0 = -std::f32::consts::FRAC_PI_2;
        arc(c.0, c.1, radius, thick, a0, a0 + std::f32::consts::TAU * f, col);
    }
}

/// Centred text with its vertical centre on `cy`.
pub fn centered(cx: &DrawCtx, text: &str, x: f32, cy: f32, size: f32, max_w: f32, w: Weight, col: Color) {
    let size = cx.fonts.fit_size(text, size, max_w, w);
    let tw = cx.fonts.width(text, size, w);
    cx.fonts.draw(text, x - tw / 2.0, cy + size * 0.35, size, w, col);
}

/// Pulsing full-widget alert ("Time is up"); the whole widget is the tap target.
pub fn alert_overlay(cx: &DrawCtx, rect: Rect, w: &WidgetView, head: &str, sub: &str, base: Rgb) {
    pace::want(15.0);
    let pulse = 0.5 + 0.5 * ((w.time * 5.0).sin() as f32);
    // opaque blend: translucent rounded rects double-blend at their corners
    let bg = mix(cx.pal.card(), base, 0.6 + 0.4 * pulse);
    rounded_rect(rect, cx.radius, color(bg));
    let r = cx.inner(rect);
    let on = color(cx.pal.bg);
    centered(cx, head, r.x + r.w / 2.0, r.y + r.h * 0.42, (r.h * 0.26).clamp(14.0, 44.0), r.w, Weight::Bold, on);
    centered(cx, sub, r.x + r.w / 2.0, r.y + r.h * 0.72, (r.h * 0.12).clamp(10.0, 16.0), r.w, Weight::Regular, on);
}

/// The widget's data document as an object, if any.
pub fn doc<'a>(w: &'a WidgetView) -> Option<&'a Value> {
    w.data.map(|d| &d.data).filter(|v| v.is_object())
}

/// `#rrggbb` option as a colour, falling back to `fallback`.
pub fn opt_color(w: &WidgetView, key: &str, fallback: Rgb) -> Rgb {
    w.opt_str(key)
        .and_then(crate::core::model::parse_hex_color)
        .unwrap_or(fallback)
}
