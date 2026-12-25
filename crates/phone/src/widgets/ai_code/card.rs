//! The look of one provider's quota card: a panel lit in the provider's colour, its mark, and a
//! gauge: one circle whose upper part is the 5 hours and whose larger lower part is the week. It
//! empties as the budget is used. Claude's gauge is made of rays, everyone else's of smooth arcs.

use macroquad::prelude::Color;
use serde_json::Value;

use super::common::{about, elapsed_fraction, fmt_span, runs_out_in, CRIT, WARN};
use super::quota::{draw_original_rings, localized_label, plan_windows, remaining, status_key};
use crate::core::i18n::{lang, t, t_args};
use crate::core::layout::Rect;
use crate::core::model::{mix, Rgb};
use crate::ui::shapes::{circle, color, rounded_rect, with_alpha};
use crate::ui::style;
use crate::ui::text::{Align, Weight};
use crate::ui::icons;
use crate::widgets::DrawCtx;

/// Colours of a provider: its gauge runs from `from` to `to`, `glow` lights the panel.
#[derive(Clone, Copy)]
pub struct Brand {
    pub from: Rgb,
    pub to: Rgb,
    pub glow: Rgb,
    rays: bool,
}

pub fn brand(id: &str, accent: Rgb) -> Brand {
    match id {
        "claude" => Brand { from: [0xd9, 0x5f, 0x3b], to: [0xff, 0xb8, 0x8f], glow: [0xe0, 0x74, 0x50], rays: true },
        "codex" => Brand { from: [0x4d, 0x6b, 0xff], to: [0x5c, 0xe6, 0xff], glow: [0x45, 0x82, 0xff], rays: false },
        _ => Brand { from: accent, to: mix(accent, [0xff; 3], 0.45), glow: accent, rays: false },
    }
}

impl Brand {
    /// The gauge turns amber and red when little is left, whatever the provider.
    pub fn of(self, severity: &str) -> (Rgb, Rgb) {
        match severity {
            "critical" => ([0xff, 0x3d, 0x55], [0xff, 0x8a, 0x80]),
            "warning" => ([0xff, 0x9a, 0x1f], [0xff, 0xd7, 0x5e]),
            _ => (self.from, self.to),
        }
    }
}

/// What a card shows besides the two main windows.
pub struct Options<'a> {
    /// Codex's latest session.
    pub session: Option<&'a Value>,
    pub extra: bool,
    pub reset: bool,
    /// Full circles as in PhoneBox instead of the two half rings.
    pub rings: bool,
}

/// The knot of the Codex app: one strand (an arc, a straight piece, a bend to the middle) turned
/// six times by 60 degrees. `size` is its diameter; the numbers are fractions of it.
fn knot(x: f32, y: f32, size: f32, col: Color) {
    const SIDE: f32 = -0.2914; // the straight piece, left of the centre
    const TOP: f32 = -0.2422; // where the arc begins
    const BEND: f32 = -0.002; // where the strand turns to the middle
    const END: f32 = 0.1663; // where it meets the next strand, below the centre
    const RADIUS: f32 = 0.2176;
    const WIDTH: f32 = 0.0578;
    const OPEN: f32 = -0.7221; // angle at which the arc disappears under the next strand
    let width = (size * WIDTH).max(1.0);
    for i in 0..6 {
        let turn = std::f32::consts::FRAC_PI_3 * i as f32;
        let (sin, cos) = turn.sin_cos();
        let at = |px: f32, py: f32| (x + (px * cos - py * sin) * size, y + (px * sin + py * cos) * size);
        let (a, b, end) = (at(SIDE, TOP), at(SIDE, BEND), at(0.0, END));
        let c = at(SIDE + RADIUS, TOP);
        style::fill_arc(c.0, c.1, RADIUS * size, width, turn - std::f32::consts::PI, turn + OPEN, col);
        style::fill_capsule(a.0, a.1, b.0, b.1, width, col);
        style::fill_capsule(b.0, b.1, end.0, end.1, width, col);
    }
}

/// Claude: a burst of rays. Codex: its knot. Others: a bolt.
fn mark(id: &str, x: f32, y: f32, size: f32, b: Brand) {
    if id == "claude" {
        const RAYS: usize = 11;
        for i in 0..RAYS {
            let (sin, cos) = (std::f32::consts::TAU * (i as f32 / RAYS as f32) - 1.45).sin_cos();
            let len = size * if i % 3 == 0 { 0.50 } else if i % 3 == 1 { 0.43 } else { 0.47 };
            let start = size * 0.10;
            let col = color(mix(b.from, b.to, 0.25 + 0.5 * (i as f32 / RAYS as f32)));
            style::fill_capsule(x + cos * start, y + sin * start, x + cos * len, y + sin * len, size * 0.105, col);
        }
        circle(x, y, size * 0.13, color(mix(b.from, b.to, 0.4)));
    } else if id == "codex" {
        knot(x, y, size, color(mix(b.to, [0xff; 3], 0.75)));
    } else {
        icons::draw("bolt", x, y, size, color(mix(b.from, b.to, 0.55)));
    }
}

/// Panel of the card, lit from behind its gauge at `light`.
fn panel(cx: &DrawCtx, r: Rect, b: Brand, light: (f32, f32, f32)) {
    let (top, bottom) = (mix(cx.pal.bg, b.glow, 0.17), mix(cx.pal.bg, b.glow, 0.045));
    style::gradient_rounded(r, cx.radius, top, bottom, if cx.pal.wallpaper { 0.86 } else { 1.0 });
    let (x, y, radius) = light;
    // stays inside the panel: the light ends at 70 % of the radii
    let (rx, ry) = ((x - r.x).min(r.right() - x) / 0.7, (y - r.y).min(r.bottom() - y) / 0.7);
    style::ambient_glow(x, y, rx.min(radius * 2.1), ry.min(radius * 2.1), b.glow, 0.24);
    style::border(r, cx.radius, 1.0, with_alpha(b.glow, 0.30));
}

/// The week takes 60 % of the circle, the 5 hours the rest: the two parts meet this far (radians)
/// above the middle on both sides.
const SPLIT: f32 = std::f32::consts::PI * 0.1;

/// One circle of radius `rad` around `(x, y)` in two parts.
fn gauge(cx: &DrawCtx, x: f32, y: f32, rad: f32, windows: [Option<&Value>; 2], b: Brand, now: i64) {
    use std::f32::consts::PI;
    let stroke = (rad * 0.125).clamp(3.0, 16.0);
    let track = color(mix(mix(cx.pal.bg, b.glow, 0.13), cx.pal.fg, 0.13));
    for (i, limit) in windows.into_iter().enumerate() {
        let upper = i == 0;
        let r = rad - stroke * if b.rays { 0.75 } else { 0.5 };
        // both run from left to right; the gap keeps the round ends of the two apart
        let gap = (stroke * 0.5 + 1.5) / r;
        let (start, sweep) = if upper {
            (PI + SPLIT + gap, PI - 2.0 * (SPLIT + gap))
        } else {
            (PI + SPLIT - gap, -(PI + 2.0 * (SPLIT - gap)))
        };
        let (c0, c1) = b.of(limit.and_then(|l| l["severity"].as_str()).unwrap_or("normal"));
        let left = limit.and_then(remaining).map(|p| (p / 100.0) as f32);
        // time left of the window: a budget mark behind it means spending too fast
        let time = limit.and_then(|l| elapsed_fraction(l["resets_at"].as_i64(), l["window_s"].as_i64(), now)).map(|f| 1.0 - f as f32);
        if b.rays {
            rays(x, y, r, stroke, start, sweep, left, time, (c0, c1), track, cx.fg());
        } else {
            smooth(x, y, r, stroke, start, sweep, left, time, (c0, c1), track, cx.fg());
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn smooth(x: f32, y: f32, r: f32, stroke: f32, start: f32, sweep: f32, left: Option<f32>, time: Option<f32>, (c0, c1): (Rgb, Rgb), track: Color, fg: Color) {
    let at = |f: f32| {
        let (sin, cos) = (start + sweep * f).sin_cos();
        (x + r * cos, y + r * sin)
    };
    style::fill_arc(x, y, r, stroke, start, start + sweep, track);
    for f in [0.0, 1.0] {
        let (tx, ty) = at(f);
        circle(tx, ty, stroke / 2.0, track);
    }
    if let Some(f) = left {
        let (from, to) = (color(c0), color(mix(c0, c1, f.max(0.35))));
        if f > 0.004 {
            let end = start + sweep * f;
            style::glow_arc(x, y, r, stroke * 4.2, start, end, with_alpha(mix(c0, c1, 0.5), 0.34));
            style::fill_arc_gradient(x, y, r, stroke, start, end, from, to);
        }
        let ((sx, sy), (ex, ey)) = (at(0.0), at(f));
        circle(sx, sy, stroke / 2.0, from);
        circle(ex, ey, stroke / 2.0, to);
        circle(ex, ey, stroke * 0.20, Color::new(1.0, 1.0, 1.0, 0.95));
    }
    if let Some(f) = time {
        let (tx, ty) = at(f);
        circle(tx, ty, stroke * 0.19, Color::new(fg.r, fg.g, fg.b, 0.62));
    }
}

#[allow(clippy::too_many_arguments)]
fn rays(x: f32, y: f32, r: f32, stroke: f32, start: f32, sweep: f32, left: Option<f32>, time: Option<f32>, (c0, c1): (Rgb, Rgb), track: Color, fg: Color) {
    // one ray per 4.6 px of the ring reads as a texture at every size
    let n = ((r * sweep.abs() / (stroke * 0.52).max(4.2)) as usize).clamp(9, 61);
    let len = stroke * 1.25;
    let thick = (r * sweep.abs() / n as f32 * 0.50).clamp(1.4, 5.0);
    let time_ray = time.map(|f| (f * (n - 1) as f32).round() as usize);
    for i in 0..n {
        let f = i as f32 / (n - 1) as f32;
        let (sin, cos) = (start + sweep * f).sin_cos();
        let lit = left.map_or(0.0, |l| (l * n as f32 - i as f32).clamp(0.0, 1.0));
        let base = color(mix(c0, c1, f));
        let col = style::blend(track, base, lit);
        let (inner, outer) = (r - len / 2.0, r + len / 2.0);
        if lit > 0.0 {
            style::fill_capsule(x + cos * inner, y + sin * inner, x + cos * outer, y + sin * outer, thick * 2.4, with_alpha(mix(c0, c1, f), 0.10 * lit));
        }
        style::fill_capsule(x + cos * inner, y + sin * inner, x + cos * outer, y + sin * outer, thick, col);
        if time_ray == Some(i) {
            let d = outer + thick * 1.5;
            circle(x + cos * d, y + sin * d, (thick * 0.5).max(1.2), Color::new(fg.r, fg.g, fg.b, 0.75));
        }
    }
}

/// `66` large with a small `%`, centred on `(x, y)`.
fn percent(cx: &DrawCtx, x: f32, y: f32, size: f32, left: Option<f64>, col: Color) {
    let Some(p) = left else {
        cx.fonts.draw_fit("—", x, y + size * 0.34, size, size * 3.0, 0.5, Weight::Bold, cx.muted());
        return;
    };
    let n = format!("{p:.0}");
    let small = size * 0.52;
    let (nw, sw) = (cx.fonts.width(&n, size, Weight::Bold), cx.fonts.width("%", small, Weight::Bold));
    let x0 = x - (nw + sw + 1.0) / 2.0;
    cx.fonts.draw(&n, x0, y + size * 0.35, size, Weight::Bold, col);
    cx.fonts.draw("%", x0 + nw + 1.0, y + size * 0.35, small, Weight::Bold, Color { a: 0.62, ..col });
}

/// Number colour: white, or the warning colour when little is left.
fn number_color(cx: &DrawCtx, limit: Option<&Value>) -> Color {
    match limit.and_then(|l| l["severity"].as_str()) {
        Some("critical") => color(CRIT),
        Some("warning") => color(WARN),
        _ => cx.fg(),
    }
}

fn ago(ms: i64) -> String {
    let s = fmt_span(ms);
    let s = s.trim_end_matches(" 0m").trim_end_matches(" 0h");
    if lang() == "ru" {
        s.replace('h', " ч").replace('m', " мин").replace('d', " д")
    } else {
        s.to_owned()
    }
}

/// `2 h 17 min` until the window starts again.
fn until(l: &Value, now: i64) -> Option<String> {
    l["resets_at"].as_i64().filter(|v| *v > now).map(|v| format!("{}{}", about(l), ago(v - now)))
}

fn window_name(i: usize) -> &'static str {
    t(if i == 0 { "p.quota.hours" } else { "p.quota.week" })
}

/// Mark, name and plan; returns the height used.
fn header(cx: &DrawCtx, p: Rect, id: &str, name: &str, plan: &str, right: &str, b: Brand) -> f32 {
    let h = (p.h * 0.13).clamp(18.0, 30.0);
    let mid = p.y + h / 2.0;
    mark(id, p.x + h * 0.42, mid, h * 0.84, b);
    let size = h * 0.66;
    let x = p.x + h * 0.84 + 7.0;
    let nw = cx.fonts.width(name, size, Weight::Bold);
    cx.fonts.draw_fit(name, x, mid + size * 0.35, size, p.right() - x, 0.0, Weight::Bold, cx.fg());
    let mut end = x + nw + 8.0;
    if !plan.is_empty() {
        let ps = size * 0.62;
        let pw = cx.fonts.width(plan, ps, Weight::Bold) + ps * 1.3;
        let pill = Rect::new(end, mid - ps * 0.88, pw, ps * 1.76);
        if pill.right() <= p.right() {
            rounded_rect(pill, pill.h / 2.0, with_alpha(b.glow, 0.26));
            cx.fonts.draw_aligned(plan, pill.x, mid + ps * 0.35, pw, ps, Align::Center, Weight::Bold, color(b.to));
            end = pill.right() + 8.0;
        }
    }
    let rs = size * 0.68;
    if !right.is_empty() && cx.fonts.width(right, rs, Weight::Regular) <= p.right() - end {
        cx.fonts.draw_aligned(right, end, mid + rs * 0.35, p.right() - end, rs, Align::Right, Weight::Regular, cx.muted());
    }
    h
}

/// The two windows with their names inside the rings.
fn numbers(cx: &DrawCtx, x: f32, y: f32, rad: f32, windows: [Option<&Value>; 2]) {
    for (i, l) in windows.into_iter().enumerate() {
        // name, number, number, name: evenly spaced around the middle
        let (number, name) = if i == 0 { (-0.235, -0.545) } else { (0.215, 0.525) };
        percent(cx, x, y + rad * number, rad * 0.37, l.and_then(remaining), number_color(cx, l));
        let ls = (rad * 0.13).clamp(8.0, 16.0);
        let ly = y + rad * name;
        cx.fonts.draw_fit(window_name(i), x, ly + ls * 0.35, ls, rad * 1.1, 0.5, Weight::Bold, cx.muted());
    }
}

/// One limit as a row: name, number, bar and when it starts again.
fn row(cx: &DrawCtx, r: Rect, l: &Value, b: Brand, now: i64, reset: bool) {
    let (c0, c1) = b.of(l["severity"].as_str().unwrap_or("normal"));
    let ls = (r.h * 0.25).clamp(10.0, 14.0);
    let ns = (r.h * 0.40).clamp(13.0, 24.0);
    let left = remaining(l);
    let num = left.map_or_else(|| "—".into(), |p| format!("{p:.0}%"));
    let nw = cx.fonts.width(&num, ns, Weight::Bold);
    let detailed = reset && r.h >= 40.0;
    let bar_h = (r.h * 0.11).clamp(4.0, 7.0);
    let block = ns + 5.0 + bar_h + if detailed { ls + 5.0 } else { 0.0 };
    let y = r.y + (r.h - block) / 2.0;
    cx.fonts.draw_aligned(&localized_label(lang(), l), r.x, y + ns * 0.80, r.w - nw - 6.0, ls, Align::Left, Weight::Bold, cx.muted());
    cx.fonts.draw(&num, r.right() - nw, y + ns * 0.80, ns, Weight::Bold, number_color(cx, Some(l)));
    let bar = Rect::new(r.x, y + ns + 5.0, r.w, bar_h);
    rounded_rect(bar, bar_h / 2.0, with_alpha(mix(cx.pal.bg, cx.pal.fg, 0.55), 0.20));
    if let Some(p) = left {
        let w = (bar.w * (p / 100.0) as f32).max(bar_h);
        rounded_rect(Rect::new(bar.x, bar.y, w, bar_h), bar_h / 2.0, color(mix(c0, c1, 0.45)));
        circle(bar.x + w - bar_h / 2.0, bar.y + bar_h / 2.0, bar_h * 0.24, Color::new(1.0, 1.0, 1.0, 0.95));
    }
    let elapsed = elapsed_fraction(l["resets_at"].as_i64(), l["window_s"].as_i64(), now);
    if let Some(f) = elapsed {
        circle(bar.x + bar.w * (1.0 - f as f32), bar.y + bar_h / 2.0, bar_h * 0.24, Color { a: 0.62, ..cx.fg() });
    }
    if !detailed {
        return;
    }
    let burns = elapsed.zip(l["window_s"].as_i64()).and_then(|(f, w)| runs_out_in(l["percent"].as_f64().unwrap_or(0.0), f, w));
    let (text, col) = if let Some(ms) = burns {
        (t_args("p.quota.full_in", &[("time", &ago(ms))]), color(WARN))
    } else if let Some(time) = until(l, now) {
        (t_args("p.quota.reset", &[("time", &time)]), cx.muted())
    } else {
        (l["desc"].as_str().unwrap_or("").to_string(), cx.muted())
    };
    let ts = cx.fonts.fit_size(&text, ls * 0.92, r.w, Weight::Regular).max(8.5);
    cx.fonts.draw_aligned(&text, r.x, bar.bottom() + ls + 3.0, r.w, ts, Align::Left, Weight::Regular, col);
}

/// Small lines at the bottom: age of an old reading, Codex's session, extra usage.
fn notes(cx: &DrawCtx, c: &Value, o: &Options, now: i64) -> Vec<(String, Color)> {
    let mut out = Vec::new();
    if c["error"].is_string() {
        let text = match c["updated_at"].as_i64() {
            Some(at) if now > at => t_args("p.quota.updated", &[("time", &ago(now - at))]),
            _ => t("p.quota.stale").to_string(),
        };
        out.push((text, color(WARN)));
    }
    if let Some(s) = o.session.filter(|s| s.is_object()) {
        let mut parts: Vec<String> = ["folder", "model"].iter().filter_map(|k| s[*k].as_str().map(String::from)).collect();
        if let (Some(u), Some(w)) = (s["context_used"].as_f64(), s["context_window"].as_f64().filter(|w| *w > 0.0)) {
            parts.push(t_args("p.quota.context", &[("n", &format!("{:.0}", (u / w * 100.0).min(100.0)))]));
        }
        if !parts.is_empty() {
            out.push((parts.join(" · "), cx.muted()));
        }
    }
    if let Some(x) = c["extra"].as_str().filter(|_| o.extra) {
        out.push((x.to_string(), cx.muted()));
    }
    out
}

/// Nothing to show yet: the mark, the name and one sentence.
fn empty(cx: &DrawCtx, r: Rect, id: &str, name: &str, error: &str, b: Brand) {
    let size = (r.h * 0.28).clamp(18.0, 54.0);
    let ts = (r.h * 0.10).clamp(9.5, 15.0);
    let text = t(status_key(error));
    let lines = cx.fonts.wrap(text, ts, r.w - 16.0, Weight::Regular);
    let block = size + 8.0 + ts * 1.5 + lines.len() as f32 * ts * 1.3;
    let (x, mut y) = (r.x + r.w / 2.0, r.y + (r.h - block) / 2.0);
    panel(cx, r, b, (x, y + size / 2.0, size));
    mark(id, x, y + size / 2.0, size, b);
    y += size + 8.0 + ts;
    cx.fonts.draw_fit(name, x, y, ts * 1.2, r.w - 12.0, 0.5, Weight::Bold, cx.fg());
    for l in lines {
        y += ts * 1.3;
        cx.fonts.draw_aligned(&l, r.x + 8.0, y, r.w - 16.0, ts, Align::Center, Weight::Regular, cx.muted());
    }
}

/// Draw the card of provider `c` into the panel `r`.
pub fn draw(cx: &DrawCtx, r: Rect, c: &Value, o: &Options, now: i64) {
    let id = c["id"].as_str().unwrap_or("");
    let b = brand(id, cx.pal.accent);
    let name = c["name"].as_str().unwrap_or("?");
    let plan = c["plan"].as_str().unwrap_or("");
    let limits = c["limits"].as_array().map(Vec::as_slice).unwrap_or_default();
    if limits.is_empty() {
        return empty(cx, r, id, name, c["error"].as_str().unwrap_or(""), b);
    }
    let plan_ids = plan_windows(limits);
    let main = plan_ids.map(|i| i.map(|i| &limits[i]));
    let paired = main.iter().any(Option::is_some);
    let others: Vec<&Value> = limits.iter().enumerate().filter(|(i, _)| !plan_ids.contains(&Some(*i))).map(|(_, l)| l).collect();
    if o.rings {
        let shown: Vec<&Value> = match main {
            _ if o.extra => limits.iter().collect(),
            [Some(a), Some(b)] => vec![a, b],
            _ => limits.iter().take(2).collect(),
        };
        let p = r.inset((r.h.min(r.w) * 0.065).clamp(7.0, 16.0));
        panel(cx, r, b, (r.x + r.w / 2.0, r.y + r.h * 0.55, r.h * 0.4));
        let h = header(cx, p, id, name, plan, &t("p.quota.used").to_lowercase(), b) + 4.0;
        let notes = notes(cx, c, o, now);
        let note = notes.first().filter(|_| p.h >= 120.0);
        let foot = if note.is_some() { 14.0 } else { 0.0 };
        draw_original_rings(cx, Rect::new(p.x, p.y + h, p.w, p.h - h - foot), &shown, now, b, o.reset);
        if let Some((text, col)) = note {
            cx.fonts.draw_fit(text, p.x + p.w / 2.0, p.bottom() - 2.0, 10.5, p.w, 0.5, Weight::Regular, *col);
        }
        return;
    }
    if !paired {
        return rows_card(cx, r, c, limits.iter().collect(), o, b, now);
    }
    let pad = (r.h.min(r.w) * 0.065).clamp(7.0, 16.0);
    let p = r.inset(pad);
    if p.h < 122.0 || p.w < 122.0 {
        return compact(cx, r, p, c, main, o, b, now);
    }
    if p.w >= p.h * 1.5 {
        return wide(cx, r, p, c, main, &others, o, b, now);
    }
    // header, gauge with the numbers inside, reset times, notes
    let head_h = (p.h * 0.13).clamp(18.0, 30.0);
    let notes = notes(cx, c, o, now);
    let note_h = 14.0;
    let extra: Vec<&Value> = if o.extra { others } else { Vec::new() };
    let resets = o.reset && p.h >= 160.0;
    let foot = if resets { (p.h * 0.145).clamp(26.0, 40.0) } else { 0.0 };
    let bottom = notes.len() as f32 * note_h + extra.len().min(2) as f32 * 15.0;
    let room = Rect::new(p.x, p.y + head_h + 4.0, p.w, p.h - head_h - 4.0 - foot - bottom - 2.0);
    let rad = (room.h / 2.06).min(room.w * 0.47);
    let (x, y) = (room.x + room.w / 2.0, room.y + room.h / 2.0);
    panel(cx, r, b, (x, y, rad));
    header(cx, p, id, name, plan, &t("p.quota.left").to_lowercase(), b);
    gauge(cx, x, y, rad, main, b, now);
    numbers(cx, x, y, rad, main);
    let mut ty = room.bottom() + 2.0;
    if resets {
        reset_columns(cx, Rect::new(p.x, ty, p.w, foot), main, now);
        ty += foot;
    }
    for l in extra.iter().take(2) {
        let text = format!("{}  {:.0}%", localized_label(lang(), l), remaining(l).unwrap_or(0.0));
        cx.fonts.draw_aligned(&text, p.x, ty + 11.0, p.w, 11.0, Align::Center, Weight::Bold, cx.muted());
        ty += 15.0;
    }
    for (text, col) in notes {
        let size = cx.fonts.fit_size(&text, 10.5, p.w, Weight::Regular).max(8.5);
        cx.fonts.draw_aligned(&text, p.x, ty + 11.0, p.w, size, Align::Center, Weight::Regular, col);
        ty += note_h;
    }
}

/// Two columns: when the 5 hours and when the week start again.
fn reset_columns(cx: &DrawCtx, r: Rect, windows: [Option<&Value>; 2], now: i64) {
    let cw = r.w / 2.0;
    let (cs, vs) = ((r.h * 0.33).clamp(8.5, 12.0), (r.h * 0.42).clamp(11.0, 16.0));
    for (i, l) in windows.into_iter().enumerate() {
        let x = r.x + cw * i as f32;
        let mid = x + cw / 2.0;
        let value = l.and_then(|l| until(l, now)).unwrap_or_else(|| "—".into());
        let vs = cx.fonts.fit_size(&value, vs, cw - 22.0, Weight::Bold);
        let vw = cx.fonts.width(&value, vs, Weight::Bold);
        let icon = vs * 0.95;
        let x0 = mid - (vw + icon + 4.0) / 2.0;
        let base = r.y + r.h - 3.0;
        cx.fonts.draw_fit(window_name(i), mid, base - vs - 3.0, cs, cw - 8.0, 0.5, Weight::Regular, cx.muted());
        icons::draw("restart", x0 + icon / 2.0, base - vs * 0.35, icon, cx.muted());
        cx.fonts.draw(&value, x0 + icon + 4.0, base, vs, Weight::Bold, cx.fg());
    }
    style::fill_capsule(r.x + cw, r.y + 6.0, r.x + cw, r.bottom() - 3.0, 1.0, with_alpha(cx.pal.fg, 0.12));
}

/// A small tile: gauge with the mark in it, the two numbers beside it.
#[allow(clippy::too_many_arguments)]
fn compact(cx: &DrawCtx, r: Rect, p: Rect, c: &Value, main: [Option<&Value>; 2], o: &Options, b: Brand, now: i64) {
    let id = c["id"].as_str().unwrap_or("");
    let side = p.w >= p.h * 1.12;
    let rad = if side { (p.h / 2.04).min(p.w * 0.29) } else { (p.h / 2.04).min(p.w * 0.47) };
    let x = if side { p.x + rad } else { p.x + p.w / 2.0 };
    let y = p.y + p.h / 2.0;
    panel(cx, r, b, (x, y, rad));
    gauge(cx, x, y, rad, main, b, now);
    if !side {
        return numbers(cx, x, y, rad, main);
    }
    mark(id, x, y, rad * 0.62, b);
    let tx = x + rad + (p.w * 0.05).clamp(5.0, 14.0);
    let tw = p.right() - tx;
    let name = c["name"].as_str().unwrap_or("?");
    let hs = (p.h * 0.14).clamp(10.0, 17.0);
    let resets = o.reset && tw >= 96.0;
    cx.fonts.draw_fit(name, tx, p.y + hs, hs, tw - 8.0, 0.0, Weight::Bold, color(b.to));
    if c["error"].is_string() {
        circle(p.right() - 3.0, p.y + hs * 0.65, 2.5, color(WARN)); // an old reading
    }
    let top = p.y + hs * 1.35;
    let rh = (p.bottom() - top) / 2.0;
    for (i, l) in main.into_iter().enumerate() {
        let y0 = top + rh * i as f32;
        let ns = (rh * 0.62).min(tw * 0.46).clamp(14.0, 40.0);
        let ls = (rh * 0.27).clamp(8.0, 14.0);
        let block = ns * 0.74 + ls * 1.25;
        let y0 = y0 + (rh - block) / 2.0;
        let num = l.and_then(remaining).map_or_else(|| "—".into(), |v| format!("{v:.0}"));
        let col = number_color(cx, l);
        cx.fonts.draw(&num, tx, y0 + ns * 0.74, ns, Weight::Bold, col);
        let nw = cx.fonts.width(&num, ns, Weight::Bold);
        cx.fonts.draw("%", tx + nw + 1.0, y0 + ns * 0.74, ns * 0.55, Weight::Bold, Color { a: 0.62, ..col });
        let mut label = window_name(i).to_string();
        if let Some(time) = l.filter(|_| resets).and_then(|l| until(l, now)) {
            label = format!("{label} · {time}");
        }
        cx.fonts.draw_fit(&label, tx, y0 + block, ls, tw, 0.0, Weight::Regular, cx.muted());
    }
}

/// A wide card: gauge on the left, every limit as a row on the right.
#[allow(clippy::too_many_arguments)]
fn wide(cx: &DrawCtx, r: Rect, p: Rect, c: &Value, main: [Option<&Value>; 2], others: &[&Value], o: &Options, b: Brand, now: i64) {
    let id = c["id"].as_str().unwrap_or("");
    let rad = (p.h / 2.04).min(p.w * 0.24);
    let (x, y) = (p.x + rad, p.y + p.h / 2.0);
    panel(cx, r, b, (x, y, rad));
    gauge(cx, x, y, rad, main, b, now);
    mark(id, x, y, rad * 0.62, b);
    let left = x + rad + (p.w * 0.045).clamp(12.0, 28.0);
    let right = Rect::new(left, p.y, p.right() - left, p.h);
    let mut list: Vec<&Value> = main.into_iter().flatten().collect();
    if o.extra {
        list.extend(others);
    }
    body(cx, right, c, &list, o, b, now, false);
}

/// Limits without the usual windows: rows only.
fn rows_card(cx: &DrawCtx, r: Rect, c: &Value, list: Vec<&Value>, o: &Options, b: Brand, now: i64) {
    let p = r.inset((r.h.min(r.w) * 0.065).clamp(7.0, 16.0));
    panel(cx, r, b, (r.x + r.w / 2.0, r.y + r.h / 2.0, r.h * 0.4));
    body(cx, p, c, &list, o, b, now, true);
}

/// Header, one row per limit, notes.
#[allow(clippy::too_many_arguments)]
fn body(cx: &DrawCtx, r: Rect, c: &Value, list: &[&Value], o: &Options, b: Brand, now: i64, with_mark: bool) {
    let name = c["name"].as_str().unwrap_or("?");
    let plan = c["plan"].as_str().unwrap_or("");
    let left = t("p.quota.left").to_lowercase();
    let head = if with_mark {
        header(cx, r, c["id"].as_str().unwrap_or(""), name, plan, &left, b)
    } else {
        // the mark is in the gauge already
        let h = (r.h * 0.13).clamp(16.0, 28.0);
        let (size, mid) = (h * 0.70, r.y + h / 2.0);
        cx.fonts.draw_fit(name, r.x, mid + size * 0.35, size, r.w * 0.6, 0.0, Weight::Bold, cx.fg());
        let nw = cx.fonts.width(name, size, Weight::Bold);
        let text = if plan.is_empty() { left } else { format!("{plan} · {left}") };
        cx.fonts.draw_fit(&text, r.right(), mid + size * 0.3, size * 0.68, (r.w - nw - 10.0).max(10.0), 1.0, Weight::Regular, cx.muted());
        h
    };
    let notes = notes(cx, c, o, now);
    let notes: Vec<_> = notes.into_iter().take(((r.h - head - 60.0) / 14.0).max(0.0) as usize).collect();
    let area = Rect::new(r.x, r.y + head + 2.0, r.w, r.h - head - 2.0 - notes.len() as f32 * 14.0);
    let fit = ((area.h / 30.0) as usize).max(1);
    let n = list.len().min(fit);
    let rh = (area.h / n.max(1) as f32).min(76.0);
    let y0 = area.y + (area.h - rh * n as f32) / 2.0;
    for (i, l) in list.iter().take(n).enumerate() {
        row(cx, Rect::new(area.x, y0 + rh * i as f32, area.w, rh), l, b, now, o.reset);
    }
    let mut y = area.bottom();
    for (text, col) in notes {
        let size = cx.fonts.fit_size(&text, 10.5, r.w, Weight::Regular).max(8.5);
        cx.fonts.draw_aligned(&text, r.x, y + 11.0, r.w, size, Align::Left, Weight::Regular, col);
        y += 14.0;
    }
}
