//! The seven MVP widgets (clock, stat, gauge, chart, meters, net, ping).
//!
//! One [`ModelWidget`] serves all of them: the view model comes from
//! [`build_model`] (pure, unit-tested in `core::model`) and is drawn here.

use macroquad::prelude::*;

use super::{DrawCtx as Ctx, WidgetImpl, WidgetRegistry, WidgetView};
use crate::core::history::HISTORY_LEN;
use crate::core::layout::Rect;
use crate::core::model::{build_model, load_color, MeterRow, Series, WidgetModel};
use crate::ui::shapes::*;
use crate::ui::text::Weight;

/// Registers the MVP widget types.
pub fn register(reg: &mut WidgetRegistry) {
    for kind in ["clock", "stat", "gauge", "chart", "meters", "net", "ping"] {
        reg.register(kind, || Box::new(ModelWidget));
    }
}

/// Stateless widget: model from the config + state, then [`draw_model`].
struct ModelWidget;

impl WidgetImpl for ModelWidget {
    fn draw(&mut self, cx: &mut Ctx, rect: Rect, w: &WidgetView) {
        let model = build_model(w.widget, w.state, w.history, w.now);
        draw_model(cx, rect, &model);
    }
}

fn pad_of(r: Rect) -> f32 {
    (r.h.min(r.w) * 0.1).clamp(5.0, 14.0)
}

fn small(r: Rect) -> f32 {
    (r.h * 0.13).clamp(9.0, 15.0)
}

fn draw_model(c: &Ctx, r: Rect, m: &WidgetModel) {
    let pad = pad_of(r);
    let inner = Rect::new(r.x + pad, r.y + pad, r.w - 2.0 * pad, r.h - 2.0 * pad);
    if inner.w < 8.0 || inner.h < 8.0 {
        return;
    }
    match m {
        WidgetModel::Clock {
            time,
            seconds,
            date,
        } => clock(c, inner, time, seconds.as_deref(), date),
        WidgetModel::Stat {
            title,
            value,
            sub,
            fraction,
        } => stat(c, inner, title, value, sub, *fraction),
        WidgetModel::Gauge {
            title,
            value,
            sub,
            fraction,
        } => gauge(c, inner, title, value, sub, *fraction),
        WidgetModel::Chart { series, scale_text } => chart(c, inner, series, scale_text),
        WidgetModel::Meters { rows } => meters(c, inner, rows),
        WidgetModel::Net {
            down,
            up,
            down_points,
            up_points,
            scale_text,
        } => net(c, inner, down, up, down_points, up_points, scale_text),
        WidgetModel::Ping {
            host,
            value,
            reachable,
            points,
        } => ping(c, inner, host, value, *reachable, points),
        WidgetModel::Unknown(kind) => {
            c.fonts.draw_fit(
                &format!("unsupported: {kind}"),
                inner.x,
                inner.y + inner.h / 2.0,
                14.0,
                inner.w,
                0.0,
                Weight::Regular,
                c.muted(),
            );
        }
    }
}

fn clock(c: &Ctx, r: Rect, time: &str, seconds: Option<&str>, date: &str) {
    let full = match seconds {
        Some(s) => format!("{time}:{s}"),
        None => time.to_string(),
    };
    let big = (r.h * 0.5).clamp(14.0, 96.0);
    let size = c.fonts.fit_size(&full, big, r.w, Weight::Bold);
    let w = c.fonts.width(&full, size, Weight::Bold);
    let cy = r.y + r.h / 2.0;
    c.fonts.draw(
        &full,
        r.x + (r.w - w) / 2.0,
        cy + size * 0.28,
        size,
        Weight::Bold,
        c.fg(),
    );
    c.fonts.draw_fit(
        date,
        r.x + r.w / 2.0,
        cy + size * 0.28 + small(r) * 1.6,
        small(r) * 1.1,
        r.w,
        0.5,
        Weight::Regular,
        c.muted(),
    );
}

fn stat(c: &Ctx, r: Rect, title: &str, value: &str, sub: &str, fraction: Option<f32>) {
    let ts = small(r);
    c.fonts.draw_fit(
        title,
        r.x,
        r.y + ts,
        ts,
        r.w,
        0.0,
        Weight::Regular,
        c.muted(),
    );
    let bar_h = 5.0;
    let bottom = if fraction.is_some() {
        r.bottom() - bar_h - 4.0
    } else {
        r.bottom()
    };
    if !sub.is_empty() {
        c.fonts.draw_fit(
            sub,
            r.x,
            bottom - 1.0,
            ts,
            r.w,
            0.0,
            Weight::Regular,
            c.muted(),
        );
    }
    let avail_top = r.y + ts + 4.0;
    let avail_bottom = bottom - if sub.is_empty() { 0.0 } else { ts + 4.0 };
    let big = ((avail_bottom - avail_top) * 0.9).clamp(14.0, 72.0);
    let size = c.fonts.fit_size(value, big, r.w, Weight::Bold);
    let base = avail_top + (avail_bottom - avail_top) / 2.0 + size * 0.36;
    let col = fraction.map_or(c.fg(), |f| color(load_color(&c.pal, f as f64 * 100.0)));
    c.fonts.draw(value, r.x, base, size, Weight::Bold, col);
    if let Some(f) = fraction {
        let y = r.bottom() - bar_h;
        rounded_rect(Rect::new(r.x, y, r.w, bar_h), bar_h / 2.0, c.track());
        if f > 0.0 {
            rounded_rect(
                Rect::new(r.x, y, (r.w * f).max(bar_h), bar_h),
                bar_h / 2.0,
                color(load_color(&c.pal, f as f64 * 100.0)),
            );
        }
    }
}

fn gauge(c: &Ctx, r: Rect, title: &str, value: &str, sub: &str, fraction: f32) {
    let ts = small(r);
    c.fonts.draw_fit(
        title,
        r.x + r.w / 2.0,
        r.y + ts,
        ts,
        r.w,
        0.5,
        Weight::Regular,
        c.muted(),
    );
    let top = r.y + ts + 6.0;
    let sub_h = if sub.is_empty() { 0.0 } else { ts + 4.0 };
    let side = (r.h - (top - r.y) - sub_h).min(r.w).max(10.0);
    let thick = (side * 0.13).clamp(4.0, 16.0);
    let radius = side / 2.0 - thick / 2.0;
    let (cx, cy) = (r.x + r.w / 2.0, top + side / 2.0);
    let (a0, sweep) = (std::f32::consts::PI * 0.75, std::f32::consts::PI * 1.5);
    arc(cx, cy, radius, thick, a0, a0 + sweep, c.track());
    if fraction > 0.003 {
        arc(
            cx,
            cy,
            radius,
            thick,
            a0,
            a0 + sweep * fraction,
            color(load_color(&c.pal, fraction as f64 * 100.0)),
        );
    }
    let inner_w = (radius * 1.5).max(10.0);
    let size = c.fonts.fit_size(value, side * 0.28, inner_w, Weight::Bold);
    let w = c.fonts.width(value, size, Weight::Bold);
    c.fonts.draw(
        value,
        cx - w / 2.0,
        cy + size * 0.35,
        size,
        Weight::Bold,
        c.fg(),
    );
    if !sub.is_empty() {
        c.fonts.draw_fit(
            sub,
            cx,
            r.bottom() - 1.0,
            ts,
            r.w,
            0.5,
            Weight::Regular,
            c.muted(),
        );
    }
}

fn chart(c: &Ctx, r: Rect, series: &[Series], scale_text: &str) {
    // legend row
    let ts = small(r);
    let mut x = r.x;
    for s in series {
        let col = color(c.pal.series(s.color));
        crate::ui::shapes::circle(x + ts * 0.35, r.y + ts * 0.6, ts * 0.3, col);
        let label = format!("{} {}", s.label, s.last_text);
        let w = c.fonts.width(&label, ts, Weight::Regular);
        c.fonts
            .draw(&label, x + ts, r.y + ts, ts, Weight::Regular, c.fg());
        x += ts + w + ts;
    }
    let plot_top = r.y + ts + 8.0;
    let plot = Rect::new(r.x, plot_top, r.w, (r.bottom() - plot_top).max(1.0));
    for q in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let y = plot.bottom() - q * plot.h;
        draw_line(plot.x, y, plot.right(), y, 1.0, c.track());
    }
    c.fonts.draw_fit(
        scale_text,
        plot.right(),
        plot.y + ts,
        ts * 0.9,
        plot.w * 0.4,
        1.0,
        Weight::Regular,
        c.muted(),
    );
    for s in series {
        sparkline(
            plot,
            &s.points,
            HISTORY_LEN,
            2.5,
            color(c.pal.series(s.color)),
        );
    }
}

fn meters(c: &Ctx, r: Rect, rows: &[MeterRow]) {
    if rows.is_empty() {
        return;
    }
    let row_h = (r.h / rows.len() as f32).min(48.0);
    let ts = (row_h * 0.38).clamp(9.0, 16.0);
    let label_w = r.w * 0.2;
    let text_w = r.w * 0.2;
    // One common size so rows look uniform: the smallest that fits every label.
    let ts = rows
        .iter()
        .map(|row| c.fonts.fit_size(&row.label, ts, label_w, Weight::Regular))
        .fold(ts, f32::min);
    for (i, row) in rows.iter().enumerate() {
        let y = r.y + i as f32 * row_h;
        let mid = y + row_h / 2.0;
        c.fonts.draw_fit(
            &row.label,
            r.x,
            mid + ts * 0.35,
            ts,
            label_w,
            0.0,
            Weight::Regular,
            c.muted(),
        );
        let bar = Rect::new(
            r.x + label_w + 4.0,
            mid - 4.0,
            r.w - label_w - text_w - 12.0,
            8.0,
        );
        rounded_rect(bar, 4.0, c.track());
        if row.fraction > 0.0 {
            rounded_rect(
                Rect::new(bar.x, bar.y, (bar.w * row.fraction).max(8.0), bar.h),
                4.0,
                color(load_color(&c.pal, row.fraction as f64 * 100.0)),
            );
        }
        c.fonts.draw_fit(
            &row.text,
            r.right(),
            mid + ts * 0.35,
            ts,
            text_w,
            1.0,
            Weight::Bold,
            c.fg(),
        );
    }
}

fn net(c: &Ctx, r: Rect, down: &str, up: &str, down_pts: &[f32], up_pts: &[f32], scale: &str) {
    let ts = small(r);
    let half = r.w / 2.0;
    if r.w < 100.0 {
        // narrow: one line per direction, the arrow says which
        let row = (r.h / 2.0).min(26.0);
        for (i, (text, up_arrow)) in [(down, false), (up, true)].into_iter().enumerate() {
            let (mid, size) = (r.y + row * (i as f32 + 0.5), (row * 0.62).clamp(9.0, 16.0));
            let col = color(c.pal.series(i));
            arrow(r.x + size * 0.35, mid, size * 0.65, up_arrow, col);
            c.fonts.draw_fit(text, r.x + size * 0.95, mid + size * 0.35, size, r.w - size * 0.95, 0.0, Weight::Bold, col);
        }
        let plot = Rect::new(r.x, r.y + row * 2.0 + 6.0, r.w, r.h - row * 2.0 - 6.0);
        if plot.h > 16.0 {
            sparkline(plot, down_pts, HISTORY_LEN, 2.0, color(c.pal.series(0)));
            sparkline(plot, up_pts, HISTORY_LEN, 2.0, color(c.pal.series(1)));
        }
        return;
    }
    for (i, (label, text, up_arrow)) in [("Down", down, false), ("Up", up, true)]
        .into_iter()
        .enumerate()
    {
        let x = r.x + i as f32 * half;
        let col = color(c.pal.series(i));
        arrow(x + ts * 0.4, r.y + ts * 0.6, ts * 0.7, up_arrow, col);
        c.fonts.draw_fit(
            label,
            x + ts * 1.1,
            r.y + ts,
            ts,
            half - ts * 1.3,
            0.0,
            Weight::Regular,
            c.muted(),
        );
        let size = c.fonts.fit_size(
            text,
            (r.h * 0.22).clamp(12.0, 34.0),
            half - 6.0,
            Weight::Bold,
        );
        c.fonts
            .draw(text, x, r.y + ts + 6.0 + size, size, Weight::Bold, col);
    }
    let top = r.y + ts + 6.0 + (r.h * 0.22).clamp(12.0, 34.0) + 8.0;
    if r.bottom() - top > 16.0 {
        let plot = Rect::new(r.x, top, r.w, r.bottom() - top);
        draw_line(
            plot.x,
            plot.bottom(),
            plot.right(),
            plot.bottom(),
            1.0,
            c.track(),
        );
        sparkline(plot, down_pts, HISTORY_LEN, 2.0, color(c.pal.series(0)));
        sparkline(plot, up_pts, HISTORY_LEN, 2.0, color(c.pal.series(1)));
        c.fonts.draw_fit(
            scale,
            plot.right(),
            plot.y + ts,
            ts * 0.9,
            plot.w * 0.4,
            1.0,
            Weight::Regular,
            c.muted(),
        );
    }
}

fn ping(c: &Ctx, r: Rect, host: &str, value: &str, reachable: bool, points: &[f32]) {
    let ts = small(r);
    let title = if host.is_empty() {
        "Ping".to_string()
    } else {
        format!("Ping {host}")
    };
    c.fonts.draw_fit(
        &title,
        r.x,
        r.y + ts,
        ts,
        r.w,
        0.0,
        Weight::Regular,
        c.muted(),
    );
    let col = if reachable {
        c.fg()
    } else {
        Color::from_rgba(0xff, 0x5c, 0x5c, 255)
    };
    let size = c
        .fonts
        .fit_size(value, (r.h * 0.34).clamp(14.0, 56.0), r.w, Weight::Bold);
    c.fonts
        .draw(value, r.x, r.y + ts + 8.0 + size, size, Weight::Bold, col);
    let top = r.y + ts + 8.0 + size + 8.0;
    if r.bottom() - top > 14.0 {
        sparkline(
            Rect::new(r.x, top, r.w, r.bottom() - top),
            points,
            HISTORY_LEN,
            2.0,
            color(c.pal.accent),
        );
    }
}
