//! Drawing primitives macroquad lacks: rounded rectangles, arcs, polylines.

use macroquad::prelude::*;

use crate::core::layout::Rect;
use crate::core::model::Rgb;

pub fn color(c: Rgb) -> Color {
    Color::from_rgba(c[0], c[1], c[2], 255)
}

pub fn with_alpha(c: Rgb, a: f32) -> Color {
    Color::new(
        c[0] as f32 / 255.0,
        c[1] as f32 / 255.0,
        c[2] as f32 / 255.0,
        a,
    )
}

pub fn rounded_rect(r: Rect, radius: f32, col: Color) {
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    if rad < 0.5 {
        draw_rectangle(r.x, r.y, r.w, r.h, col);
        return;
    }
    draw_rectangle(r.x + rad, r.y, r.w - 2.0 * rad, r.h, col);
    draw_rectangle(r.x, r.y + rad, rad, r.h - 2.0 * rad, col);
    draw_rectangle(r.right() - rad, r.y + rad, rad, r.h - 2.0 * rad, col);
    for (cx, cy) in [
        (r.x + rad, r.y + rad),
        (r.right() - rad, r.y + rad),
        (r.x + rad, r.bottom() - rad),
        (r.right() - rad, r.bottom() - rad),
    ] {
        draw_circle(cx, cy, rad, col);
    }
}

/// Ring segment from angle `a0` to `a1` (radians, 0 = right, clockwise on screen).
pub fn arc(cx: f32, cy: f32, radius: f32, thickness: f32, a0: f32, a1: f32, col: Color) {
    let steps = (((a1 - a0).abs() / std::f32::consts::TAU) * 96.0)
        .ceil()
        .max(2.0) as usize;
    let point = |a: f32| (cx + radius * a.cos(), cy + radius * a.sin());
    let mut prev = point(a0);
    for i in 1..=steps {
        let a = a0 + (a1 - a0) * i as f32 / steps as f32;
        let p = point(a);
        draw_line(prev.0, prev.1, p.0, p.1, thickness, col);
        prev = p;
    }
    // round caps
    let (s, e) = (point(a0), point(a1));
    draw_circle(s.0, s.1, thickness / 2.0, col);
    draw_circle(e.0, e.1, thickness / 2.0, col);
}

/// Polyline of normalised samples (`0..=1`, newest last) in `r`, right-aligned
/// on a time axis of `slots` samples.
pub fn sparkline(r: Rect, points: &[f32], slots: usize, thickness: f32, col: Color) {
    if points.len() < 2 || slots < 2 {
        return;
    }
    let step = r.w / (slots - 1) as f32;
    let x_of = |i: usize| r.right() - (points.len() - 1 - i) as f32 * step;
    let y_of = |v: f32| r.bottom() - v.clamp(0.0, 1.0) * r.h;
    for i in 1..points.len() {
        draw_line(
            x_of(i - 1),
            y_of(points[i - 1]),
            x_of(i),
            y_of(points[i]),
            thickness,
            col,
        );
    }
}

/// Small filled triangle pointing up or down (used as ↑ / ↓ glyphs).
pub fn arrow(cx: f32, cy: f32, size: f32, up: bool, col: Color) {
    let h = size / 2.0;
    if up {
        draw_triangle(
            vec2(cx, cy - h),
            vec2(cx - h, cy + h),
            vec2(cx + h, cy + h),
            col,
        );
    } else {
        draw_triangle(
            vec2(cx, cy + h),
            vec2(cx - h, cy - h),
            vec2(cx + h, cy - h),
            col,
        );
    }
}
