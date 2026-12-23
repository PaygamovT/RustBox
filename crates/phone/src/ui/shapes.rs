//! Drawing toolkit: colours, rounded rectangles, circles, rings, arcs, lines,
//! sparklines, progress bars and clipping. All coordinates are logical pixels.

use crate::ui::screen::{screen_dpi_scale, screen_height, screen_width};
use macroquad::prelude::*;

use crate::core::layout::Rect;
use crate::core::model::Rgb;

/// Opaque macroquad colour from 8-bit RGB.
pub fn color(c: Rgb) -> Color {
    Color::from_rgba(c[0], c[1], c[2], 255)
}

/// Colour from RGB and an alpha in `0.0..=1.0`.
pub fn with_alpha(c: Rgb, a: f32) -> Color {
    Color::new(
        c[0] as f32 / 255.0,
        c[1] as f32 / 255.0,
        c[2] as f32 / 255.0,
        a,
    )
}

/// Filled rectangle with rounded corners (`radius` is capped to half the shorter side). One
/// polygon, so translucent colours have no darker overlaps in the corners.
pub fn rounded_rect(r: Rect, radius: f32, col: Color) {
    super::style::fill_rounded(r, radius, col);
}

/// Ring segment from angle `a0` to `a1` (radians, 0 = right, clockwise on screen).
pub fn arc(cx: f32, cy: f32, radius: f32, thickness: f32, a0: f32, a1: f32, col: Color) {
    super::style::fill_arc(cx, cy, radius, thickness, a0, a1, col);
    // round caps; a closed ring needs none
    if (a1 - a0).abs() < std::f32::consts::TAU * 0.999 {
        for a in [a0, a1] {
            circle(
                cx + radius * a.cos(),
                cy + radius * a.sin(),
                thickness / 2.0,
                col,
            );
        }
    }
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
    super::style::sparkline_fill(
        r,
        points,
        slots,
        [
            (col.r * 255.0) as u8,
            (col.g * 255.0) as u8,
            (col.b * 255.0) as u8,
        ],
    );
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

/// Filled circle.
pub fn circle(cx: f32, cy: f32, radius: f32, col: Color) {
    super::style::fill_circle(cx, cy, radius, col);
}

/// Circle outline of the given stroke `thickness` (centred on `radius`).
pub fn ring(cx: f32, cy: f32, radius: f32, thickness: f32, col: Color) {
    arc(cx, cy, radius, thickness, 0.0, std::f32::consts::TAU, col);
}

/// Straight line segment.
pub fn line(x0: f32, y0: f32, x1: f32, y1: f32, thickness: f32, col: Color) {
    draw_line(x0, y0, x1, y1, thickness, col);
}

/// Connected line through `points` (empty or single points draw nothing).
pub fn polyline(points: &[(f32, f32)], thickness: f32, col: Color) {
    for w in points.windows(2) {
        draw_line(w[0].0, w[0].1, w[1].0, w[1].1, thickness, col);
    }
}

/// Horizontal progress bar: `track` full width, `fill` for `fraction` (`0..=1`,
/// at least a dot wide when non-zero). Pill-shaped.
pub fn progress_bar(r: Rect, fraction: f32, track: Color, fill: Color) {
    let rad = r.h / 2.0;
    rounded_rect(r, rad, track);
    let f = fraction.clamp(0.0, 1.0);
    if f > 0.0 {
        rounded_rect(Rect::new(r.x, r.y, (r.w * f).max(r.h), r.h), rad, fill);
    }
}

/// Drawing goes into a texture, whose rows run the other way.
static INTO_TEXTURE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn into_texture(on: bool) {
    INTO_TEXTURE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Start clipping drawing to `r` (scissor). Returns `false` when `r` is entirely
/// off-screen - then skip drawing and still call [`clip_end`].
pub fn clip_begin(r: Rect) -> bool {
    let k = screen_dpi_scale().max(1.0);
    let (sw, sh) = (screen_width() * k, screen_height() * k);
    let x0 = (r.x * k).floor().max(0.0);
    let y0 = (r.y * k).floor().max(0.0);
    let x1 = (r.right() * k).ceil().min(sw);
    let y1 = (r.bottom() * k).ceil().min(sh);
    if x1 <= x0 || y1 <= y0 {
        return false;
    }
    let y0_gl = if INTO_TEXTURE.load(std::sync::atomic::Ordering::Relaxed) {
        sh - y1
    } else {
        y0
    };
    // macroquad flips y itself: the rectangle is given from the top-left corner.
    let gl = unsafe { get_internal_gl() };
    gl.quad_gl.scissor(Some((
        x0 as i32,
        y0_gl as i32,
        (x1 - x0) as i32,
        (y1 - y0) as i32,
    )));
    true
}

/// Stop clipping (always safe to call).
pub fn clip_end() {
    let gl = unsafe { get_internal_gl() };
    gl.quad_gl.scissor(None);
}
