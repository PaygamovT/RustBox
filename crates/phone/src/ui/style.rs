//! Shared look of the panel: glassy gradient cards, ambient backdrop, section labels in
//! per-metric accent colours, pills (toasts, page name), elongated-dot pager and soft
//! sparkline fills. Everything draws without per-frame heap allocation (vertices live on the
//! stack, uppercase labels are cached).

use std::cell::RefCell;
use std::collections::HashMap;

use macroquad::models::Vertex;
use macroquad::prelude::*;

use super::shapes::{color, rounded_rect, with_alpha};
use super::text::{Fonts, Weight};
use crate::core::layout::{Dot, Rect};
use crate::core::model::{mix, CardStyle, Palette, Rgb};

/// Metric accent colours of the section labels.
pub const TEAL: Rgb = [0x2f, 0xd3, 0xb5];
pub const GREEN: Rgb = [0x6c, 0xdc, 0x5a];
pub const PURPLE: Rgb = [0xa7, 0x8b, 0xfa];
pub const ORANGE: Rgb = [0xf5, 0xa6, 0x23];

const SEG: usize = 12;
const PTS: usize = 4 * (SEG + 1);

fn rgba(c: Rgb, a: f32) -> [u8; 4] {
    [c[0], c[1], c[2], (a.clamp(0.0, 1.0) * 255.0) as u8]
}

fn vert(x: f32, y: f32, c: [u8; 4]) -> Vertex {
    Vertex {
        position: vec3(x, y, 0.0),
        uv: vec2(0.0, 0.0),
        color: c,
        normal: vec4(0.0, 0.0, 0.0, 0.0),
    }
}

fn submit(v: &[Vertex], idx: &[u16]) {
    let gl = unsafe { get_internal_gl() };
    gl.quad_gl.texture(None);
    gl.quad_gl.geometry(v, idx);
}

/// Clockwise outline of a rounded rectangle.
fn outline(r: Rect, radius: f32) -> [(f32, f32); PTS] {
    outline_normals(r, radius).map(|(x, y, _, _)| (x, y))
}

/// Clockwise outline with the outward direction at every point: `(x, y, nx, ny)`.
fn outline_normals(r: Rect, radius: f32) -> [(f32, f32, f32, f32); PTS] {
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    let mut out = [(0.0, 0.0, 0.0, 0.0); PTS];
    // (corner centre, start angle) in screen space: TL, TR, BR, BL
    let corners = [
        (r.x + rad, r.y + rad, std::f32::consts::PI),
        (r.right() - rad, r.y + rad, std::f32::consts::PI * 1.5),
        (r.right() - rad, r.bottom() - rad, 0.0),
        (r.x + rad, r.bottom() - rad, std::f32::consts::FRAC_PI_2),
    ];
    for (c, (cx, cy, a0)) in corners.iter().enumerate() {
        for i in 0..=SEG {
            let (sin, cos) = (a0 + std::f32::consts::FRAC_PI_2 * i as f32 / SEG as f32).sin_cos();
            out[c * (SEG + 1) + i] = (cx + rad * cos, cy + rad * sin, cos, sin);
        }
    }
    out
}

/// Half a device pixel. Android draws without multisampling, so every curved edge here fades out
/// over one pixel by itself.
fn feather() -> f32 {
    0.5 / super::screen::screen_dpi_scale().max(0.5)
}

fn clear(mut c: [u8; 4]) -> [u8; 4] {
    c[3] = 0;
    c
}

/// Convex shape as a fan around `centre` with a soft edge; `at(i)` = point, normal and colour.
fn soft_fan<const N: usize>(
    centre: Vertex,
    pts: &[(f32, f32, f32, f32); N],
    colour: impl Fn(f32) -> [u8; 4],
) {
    let f = feather();
    let mut v = Vec::with_capacity(N * 2 + 1);
    let mut idx = Vec::with_capacity(N * 9);
    v.push(centre);
    for (x, y, nx, ny) in pts {
        let c = colour(*y);
        v.push(vert(x - nx * f, y - ny * f, c));
        v.push(vert(x + nx * f, y + ny * f, clear(c)));
    }
    for i in 0..N as u16 {
        let j = (i + 1) % N as u16;
        let (a, b) = (1 + i * 2, 1 + j * 2);
        idx.extend_from_slice(&[0, a, b, a, a + 1, b, b, a + 1, b + 1]);
    }
    submit(&v, &idx);
}

/// Rounded rectangle filled with a vertical gradient `top -> bottom`.
pub fn gradient_rounded(r: Rect, radius: f32, top: Rgb, bottom: Rgb, alpha: f32) {
    if r.w < 1.0 || r.h < 1.0 {
        return;
    }
    let mid = rgba(mix(top, bottom, 0.5), alpha);
    soft_fan(
        vert(r.x + r.w / 2.0, r.y + r.h / 2.0, mid),
        &outline_normals(r, radius),
        |y| rgba(mix(top, bottom, ((y - r.y) / r.h).clamp(0.0, 1.0)), alpha),
    );
}

/// Rounded rectangle in one colour (alpha included), drawn as a single polygon.
pub fn fill_rounded(r: Rect, radius: f32, col: Color) {
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    if radius < 0.5 {
        draw_rectangle(r.x, r.y, r.w, r.h, col);
        return;
    }
    let c: [u8; 4] = col.into();
    let centre = vert(r.x + r.w / 2.0, r.y + r.h / 2.0, c);
    soft_fan(centre, &outline_normals(r, radius), |_| c);
}

/// Filled circle with a soft edge.
pub fn fill_circle(cx: f32, cy: f32, radius: f32, col: Color) {
    if radius <= 0.0 {
        return;
    }
    let c: [u8; 4] = col.into();
    fn pts<const N: usize>(cx: f32, cy: f32, r: f32) -> [(f32, f32, f32, f32); N] {
        std::array::from_fn(|i| {
            let (sin, cos) = (std::f32::consts::TAU * i as f32 / N as f32).sin_cos();
            (cx + r * cos, cy + r * sin, cos, sin)
        })
    }
    let centre = vert(cx, cy, c);
    if radius < 6.0 {
        soft_fan(centre, &pts::<16>(cx, cy, radius), |_| c);
    } else if radius < 30.0 {
        soft_fan(centre, &pts::<40>(cx, cy, radius), |_| c);
    } else {
        soft_fan(centre, &pts::<88>(cx, cy, radius), |_| c);
    }
}

/// Straight stroke with round ends and a soft edge.
pub fn fill_capsule(x0: f32, y0: f32, x1: f32, y1: f32, thickness: f32, col: Color) {
    const HALF: usize = 7;
    let along = (y1 - y0).atan2(x1 - x0);
    let rad = thickness / 2.0;
    let pts: [(f32, f32, f32, f32); HALF * 2] = std::array::from_fn(|i| {
        let ((ex, ey), start, k) = if i < HALF {
            ((x1, y1), along - std::f32::consts::FRAC_PI_2, i)
        } else {
            ((x0, y0), along + std::f32::consts::FRAC_PI_2, i - HALF)
        };
        let (sin, cos) = (start + std::f32::consts::PI * k as f32 / (HALF - 1) as f32).sin_cos();
        (ex + rad * cos, ey + rad * sin, cos, sin)
    });
    let c: [u8; 4] = col.into();
    soft_fan(vert((x0 + x1) / 2.0, (y0 + y1) / 2.0, c), &pts, |_| c);
}

/// Ring segment in one colour.
pub fn fill_arc(cx: f32, cy: f32, radius: f32, thickness: f32, a0: f32, a1: f32, col: Color) {
    fill_arc_gradient(cx, cy, radius, thickness, a0, a1, col, col);
}

/// Ring segment whose colour runs from `c0` at angle `a0` to `c1` at `a1`. One strip with shared
/// vertices (separate line pieces leave visible seams) and soft edges.
#[allow(clippy::too_many_arguments)]
pub fn fill_arc_gradient(
    cx: f32,
    cy: f32,
    radius: f32,
    thickness: f32,
    a0: f32,
    a1: f32,
    c0: Color,
    c1: Color,
) {
    const MAX: usize = 96;
    let turn = (a1 - a0).abs() / std::f32::consts::TAU;
    let n = ((turn * MAX as f32).ceil() as usize).clamp(2, MAX);
    let f = feather();
    let half = thickness / 2.0;
    let radii = [
        radius - half - f,
        radius - half + f,
        radius + half - f,
        radius + half + f,
    ]
    .map(|r| r.max(0.0));
    let mut v = [vert(0.0, 0.0, [0; 4]); (MAX + 1) * 4];
    let mut idx = [0u16; MAX * 18];
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let (sin, cos) = (a0 + (a1 - a0) * t).sin_cos();
        let c: [u8; 4] = blend(c0, c1, t).into();
        for (k, r) in radii.iter().enumerate() {
            let c = if k == 0 || k == 3 { clear(c) } else { c };
            v[i * 4 + k] = vert(cx + r * cos, cy + r * sin, c);
        }
    }
    for i in 0..n {
        for k in 0..3 {
            let q = (i * 4 + k) as u16;
            let at = (i * 3 + k) * 6;
            idx[at..at + 6].copy_from_slice(&[q, q + 1, q + 4, q + 4, q + 1, q + 5]);
        }
    }
    submit(&v[..(n + 1) * 4], &idx[..n * 18]);
}

/// Light around a ring segment: strongest on the ring, gone at `width / 2` from it.
#[allow(clippy::too_many_arguments)]
pub fn glow_arc(cx: f32, cy: f32, radius: f32, width: f32, a0: f32, a1: f32, col: Color) {
    const MAX: usize = 48;
    const CAP: usize = 8;
    let c: [u8; 4] = col.into();
    let n = (((a1 - a0).abs() / std::f32::consts::TAU * MAX as f32).ceil() as usize).clamp(2, MAX);
    let half = width / 2.0;
    let mut v = Vec::with_capacity((MAX + 1) * 3 + (CAP + 2) * 2);
    let mut idx = Vec::with_capacity(MAX * 12 + CAP * 6);
    for i in 0..=n {
        let (sin, cos) = (a0 + (a1 - a0) * i as f32 / n as f32).sin_cos();
        for (r, c) in [
            ((radius - half).max(0.0), clear(c)),
            (radius, c),
            (radius + half, clear(c)),
        ] {
            v.push(vert(cx + r * cos, cy + r * sin, c));
        }
    }
    for i in 0..n {
        for k in 0..2 {
            let q = (i * 3 + k) as u16;
            idx.extend_from_slice(&[q, q + 1, q + 3, q + 3, q + 1, q + 4]);
        }
    }
    // half discs over both ends
    let turn = (a1 - a0).signum();
    for (a, side) in [(a0, -turn), (a1, turn)] {
        let (x, y) = (cx + radius * a.cos(), cy + radius * a.sin());
        let centre = v.len() as u16;
        v.push(vert(x, y, c));
        for i in 0..=CAP {
            let (sin, cos) = (a + side * std::f32::consts::PI * i as f32 / CAP as f32).sin_cos();
            v.push(vert(x + half * cos, y + half * sin, clear(c)));
            if i > 0 {
                let k = centre + i as u16;
                idx.extend_from_slice(&[centre, k, k + 1]);
            }
        }
    }
    submit(&v, &idx);
}

/// Colour between `a` and `b`, alpha included.
pub fn blend(a: Color, b: Color, t: f32) -> Color {
    let m = |x: f32, y: f32| x + (y - x) * t;
    Color::new(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b), m(a.a, b.a))
}

/// Thin rounded outline.
pub fn border(r: Rect, radius: f32, thickness: f32, col: Color) {
    let pts = outline(r, radius);
    for i in 0..PTS {
        let (a, b) = (pts[i], pts[(i + 1) % PTS]);
        draw_line(a.0, a.1, b.0, b.1, thickness, col);
    }
}

/// Card background: glassy gradient + thin border when the theme asks for it, else flat.
pub fn card(r: Rect, radius: f32, pal: &Palette) {
    // with a wallpaper behind, cards let a little of it through
    let alpha = if pal.wallpaper { 0.82 } else { 1.0 };
    match pal.card_style {
        CardStyle::Classic => {
            rounded_rect(r, radius, with_alpha(pal.fg, 0.045 * alpha));
            border(r, radius, 1.0, with_alpha(pal.fg, 0.08));
        }
        CardStyle::Flat => {
            let mut c = color(pal.card());
            c.a = alpha;
            rounded_rect(r, radius, c);
        }
        CardStyle::Outline => {
            let mut fill = color(pal.bg);
            fill.a = if pal.wallpaper { 0.28 } else { 0.0 };
            if fill.a > 0.0 {
                rounded_rect(r, radius, fill);
            }
            border(r, radius, 1.5, with_alpha(mix(pal.bg, pal.fg, 0.45), 1.0));
        }
        CardStyle::Glass => {
            let (top, bot) = card_gradient(pal);
            gradient_rounded(r, radius, top, bot, alpha);
            border(r, radius, 1.0, with_alpha(pal.fg, 0.08));
        }
    }
}

/// Top and bottom colour of a glass card.
pub fn card_gradient(pal: &Palette) -> (Rgb, Rgb) {
    (
        mix(mix(pal.bg, pal.fg, 0.055), pal.tint, 0.061),
        mix(mix(pal.bg, pal.fg, 0.029), pal.tint, 0.029),
    )
}

/// Page background with a faint ambient tint in two corners.
pub fn backdrop(w: f32, h: f32, pal: &Palette) {
    if !pal.glass || pal.wallpaper {
        return;
    }
    if pal.card_style == CardStyle::Classic {
        // Two soft, elliptical ambient glows, as in PhoneBox's classic display.
        // A small mesh keeps the effect cheap on low-end Android GPUs.
        ambient_glow(w * 0.78, h * 0.30, w * 0.60, h * 0.80, pal.tint, 0.16);
        ambient_glow(w * 0.10, h, w * 0.50, h * 0.60, pal.tint, 0.06);
        return;
    }
    let tl = rgba(mix(pal.bg, pal.tint, 0.065), 1.0);
    let br = rgba(mix(pal.bg, pal.tint, 0.055), 1.0);
    let bg = rgba(pal.bg, 1.0);
    let v = [
        vert(0.0, 0.0, tl),
        vert(w, 0.0, bg),
        vert(w, h, br),
        vert(0.0, h, bg),
    ];
    submit(&v, &[0, 1, 2, 0, 2, 3]);
}

/// Soft elliptical light that fades to nothing at 70 % of its radii.
pub fn ambient_glow(cx: f32, cy: f32, rx: f32, ry: f32, colour: Rgb, opacity: f32) {
    const SEGS: usize = 32;
    let mut vertices = Vec::with_capacity(1 + SEGS * 2);
    let mut indices = Vec::with_capacity(SEGS * 9);
    vertices.push(vert(cx, cy, rgba(colour, opacity)));
    for (radius, alpha) in [(0.35, opacity * 0.5), (0.7, 0.0)] {
        for i in 0..SEGS {
            let a = std::f32::consts::TAU * i as f32 / SEGS as f32;
            vertices.push(vert(
                cx + a.cos() * rx * radius,
                cy + a.sin() * ry * radius,
                rgba(colour, alpha),
            ));
        }
    }
    for i in 0..SEGS {
        let j = (i + 1) % SEGS;
        let a = (1 + i) as u16;
        let b = (1 + j) as u16;
        let c = (1 + SEGS + i) as u16;
        let d = (1 + SEGS + j) as u16;
        indices.extend([0, a, b, a, c, b, b, c, d]);
    }
    submit(&vertices, &indices);
}
/// Pill with text centred at `(cx, cy)`; returns its rect.
#[allow(clippy::too_many_arguments)]
pub fn pill(
    fonts: &Fonts,
    pal: &Palette,
    text: &str,
    cx: f32,
    cy: f32,
    max_w: f32,
    size: f32,
    edge: Rgb,
    alpha: f32,
) -> Rect {
    let size = fonts.fit_size(text, size, (max_w - 28.0).max(10.0), Weight::Bold);
    let w = fonts.width(text, size, Weight::Bold) + 28.0;
    let h = size + 16.0;
    let r = Rect::new(cx - w / 2.0, cy - h / 2.0, w, h);
    gradient_rounded(
        r,
        h / 2.0,
        mix(pal.bg, pal.tint, 0.20),
        mix(pal.bg, pal.tint, 0.10),
        0.96 * alpha,
    );
    border(r, h / 2.0, 1.0, with_alpha(edge, 0.55 * alpha));
    let mut c = color(pal.fg);
    c.a = alpha;
    fonts.draw(
        text,
        r.x + 14.0,
        r.y + h / 2.0 + size * 0.35,
        size,
        Weight::Bold,
        c,
    );
    r
}

/// Fade factor of something shown `0..=life` seconds: quick fade in, fade out at the end.
pub fn fade(age: f64, life: f64) -> f32 {
    ((age / 0.18).min(((life - age) / 0.35).max(0.0))).clamp(0.0, 1.0) as f32
}

/// Pager dots: small dots, the current one elongated and bright.
pub fn pager_dots(dots: &[Dot], pal: &Palette) {
    let dim = with_alpha(mix(pal.bg, pal.fg, 0.38), 1.0);
    for d in dots {
        if d.active {
            let r = d.radius * 0.72;
            let rect = Rect::new(d.cx - r * 2.7, d.cy - r, r * 5.4, r * 2.0);
            rounded_rect(rect, r, color(pal.accent));
        } else {
            super::shapes::circle(d.cx, d.cy, d.radius * 0.62, dim);
        }
    }
}

/// Accent colour of a section label from its first word (`None` = unknown label).
pub fn label_rgb(text: &str) -> Option<Rgb> {
    match text {
        "Сеть" => return Some(ORANGE),
        "Память" => return Some(PURPLE),
        "Процессор" => return Some(TEAL),
        "Графика" => return Some(GREEN),
        _ => {}
    }
    let word = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|w| !w.is_empty())?;
    const TABLE: &[(&str, Rgb)] = &[
        ("cpu", TEAL),
        ("processor", TEAL),
        ("gpu", GREEN),
        ("graphics", GREEN),
        ("ram", PURPLE),
        ("memory", PURPLE),
        ("vram", GREEN),
        ("net", ORANGE),
        ("network", ORANGE),
        ("download", ORANGE),
        ("upload", ORANGE),
        ("ping", ORANGE),
        ("disk", TEAL),
        ("swap", PURPLE),
    ];
    TABLE
        .iter()
        .find(|(k, _)| word.eq_ignore_ascii_case(k))
        .map(|(_, c)| *c)
}

thread_local! {
    static UPPER: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

/// Uppercase `text` through a small cache (no allocation once seen).
fn with_upper<R>(text: &str, f: impl FnOnce(&str) -> R) -> R {
    UPPER.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 512 {
            c.clear();
        }
        if !c.contains_key(text) {
            c.insert(text.to_string(), text.to_uppercase());
        }
        f(&c[text])
    })
}

/// Small bold UPPERCASE section label; the colour comes from the metric name, else from the
/// accent. `x` is the left edge (anchor 0) / right edge (anchor 1), `base` the baseline.
/// Returns the drawn width.
#[allow(clippy::too_many_arguments)]
pub fn section_label(
    fonts: &Fonts,
    pal: &Palette,
    text: &str,
    x: f32,
    base: f32,
    size: f32,
    max_w: f32,
    anchor: f32,
) -> f32 {
    let col = label_rgb(text).unwrap_or_else(|| mix(mix(pal.bg, pal.fg, 0.80), pal.accent, 0.55));
    with_upper(&crate::core::phrases::say(text), |t| {
        let s = fonts.fit_size(t, size * 0.92, max_w, Weight::Bold);
        let w = fonts.width(t, s, Weight::Bold);
        fonts.draw(t, x - w * anchor, base, s, Weight::Bold, color(col));
        w
    })
}

/// Soft area under a sparkline (alpha fades to nothing at the bottom).
pub fn sparkline_fill(r: Rect, points: &[f32], slots: usize, col: Rgb) {
    if points.len() < 2 || slots < 2 {
        return;
    }
    let step = r.w / (slots - 1) as f32;
    let x_of = |i: usize| r.right() - (points.len() - 1 - i) as f32 * step;
    let y_of = |v: f32| r.bottom() - v.clamp(0.0, 1.0) * r.h;
    let (top, bot) = (rgba(col, 0.22), rgba(col, 0.0));
    // shared vertices per column (no seams), in chunks that fit the stack buffers
    const CHUNK: usize = 48;
    let mut start = 0;
    while start + 1 < points.len() {
        let end = (start + CHUNK).min(points.len() - 1);
        let n = end - start + 1;
        let mut v = [vert(0.0, 0.0, [0; 4]); CHUNK * 2 + 2];
        let mut idx = [0u16; CHUNK * 6];
        for k in 0..n {
            let i = start + k;
            let x = x_of(i);
            v[k * 2] = vert(x, y_of(points[i]), top);
            v[k * 2 + 1] = vert(x, r.bottom(), bot);
        }
        for k in 0..n - 1 {
            let q = (k * 2) as u16;
            idx[k * 6..k * 6 + 6].copy_from_slice(&[q, q + 2, q + 1, q + 1, q + 2, q + 3]);
        }
        submit(&v[..n * 2], &idx[..(n - 1) * 6]);
        start = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_colours() {
        assert_eq!(label_rgb("CPU"), Some(TEAL));
        assert_eq!(label_rgb("processor · memory"), Some(TEAL));
        assert_eq!(label_rgb("Memory"), Some(PURPLE));
        assert_eq!(label_rgb("Network"), Some(ORANGE));
        assert_eq!(label_rgb("Internet"), None);
        assert_eq!(label_rgb(""), None);
    }

    #[test]
    fn fade_curve() {
        assert_eq!(fade(0.0, 3.0), 0.0);
        assert_eq!(fade(1.0, 3.0), 1.0);
        assert!(fade(2.9, 3.0) < 0.5);
        assert_eq!(fade(3.5, 3.0), 0.0);
    }
}
