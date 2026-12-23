//! Drawing and interaction helpers shared by the deck-audio widgets: text, icons, meters, tap
//! regions and the fader bank (drag with the pointer capture of the media-input group).

use std::collections::HashMap;

use macroquad::prelude::*;
use crate::ui::pace;
use crate::ui::screen::{screen_width, mouse_position};
use serde_json::{json, Value};

use super::model::{bank_layout, hold, smooth, track_value, Scale};
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, color, line, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::media_input::capture;
use crate::widgets::{Action, DrawCtx, WidgetView};

/// `(data, rev)` of a feed that has data.
pub fn feed<'a>(w: &'a WidgetView, id: &str) -> Option<(&'a Value, u64)> {
    // `audio-duck` also finds `audio-duck:25`
    let full = w.feed_ids().into_iter().find(|i| i == id || i.strip_prefix(id).is_some_and(|r| r.starts_with(':')))?;
    // one failed sample does not blank the widget: the event still carries the last good data
    w.feed(&full).filter(|f| f.ok || !f.data.is_null()).map(|f| (&f.data, f.rev))
}

/// Feed data, or the message to show instead (`None` data).
pub fn data_or_note<'a>(cx: &DrawCtx, r: Rect, w: &'a WidgetView, id: &str, what: &str) -> Option<&'a Value> {
    match feed(w, id) {
        None => {
            note(cx, r, "waiting for audio...");
            None
        }
        Some((d, _)) if d["supported"] == json!(false) => {
            note(cx, r, &format!("{what}: Windows only"));
            None
        }
        Some((d, _)) => Some(d),
    }
}

pub fn note(cx: &DrawCtx, r: Rect, text: &str) {
    crate::ui::empty::draw(cx, r, text);
}

pub fn text_left(cx: &DrawCtx, text: &str, x: f32, mid: f32, size: f32, max_w: f32, weight: Weight, col: Color) {
    cx.fonts.draw_aligned(text, x, mid + size * 0.35, max_w, size, Align::Left, weight, col);
}

pub fn text_right(cx: &DrawCtx, text: &str, x: f32, mid: f32, size: f32, max_w: f32, weight: Weight, col: Color) {
    cx.fonts.draw_aligned(text, x, mid + size * 0.35, max_w, size, Align::Right, weight, col);
}

pub fn text_center(cx: &DrawCtx, text: &str, cxp: f32, mid: f32, size: f32, max_w: f32, weight: Weight, col: Color) {
    cx.fonts.draw_aligned(text, cxp - max_w / 2.0, mid + size * 0.35, max_w, size, Align::Center, weight, col);
}

/// Title row when the widget has a `title` option; returns the area left below it.
pub fn with_title(cx: &DrawCtx, r: Rect, w: &WidgetView) -> Rect {
    let t = w.opt_str("title").unwrap_or("");
    if t.is_empty() {
        return r;
    }
    text_left(cx, t, r.x, r.y + 8.0, 13.0, r.w, Weight::Bold, cx.muted());
    Rect::new(r.x, r.y + 22.0, r.w, (r.h - 22.0).max(0.0))
}

/// Small controls need a purpose even when the device has an unhelpful driver name.
pub fn control_title(cx: &DrawCtx, r: Rect, w: &WidgetView, icon: &str, key: &str) -> Rect {
    if r.h < 78.0 || r.w < 80.0 || w.opt_str("title").is_some_and(|s| !s.is_empty()) {
        return with_title(cx, r, w);
    }
    let tint = crate::ui::icons::tint(icon).unwrap_or(cx.accent());
    crate::ui::icons::draw(icon, r.x + 7.0, r.y + 7.0, 16.0, tint);
    cx.fonts.draw_fit(crate::core::i18n::t(key), r.x + 19.0, r.y + 11.0, 11.0, r.w - 19.0, 0.0, Weight::Bold, tint);
    Rect::new(r.x, r.y + 20.0, r.w, r.h - 20.0)
}

/// Pointer is pressed inside `r` and the widget `outer` is fully on screen (not mid page swipe).
pub fn pressed_in(r: Rect, outer: Rect) -> bool {
    let (mx, my) = mouse_position();
    is_mouse_button_pressed(MouseButton::Left) && r.contains(mx, my) && outer.x >= -1.0 && outer.right() <= screen_width() + 1.0
}

pub fn pointer_down() -> bool {
    is_mouse_button_down(MouseButton::Left)
}

// ------------------------------------------------------------------ icons

pub fn speaker_icon(cx: f32, cy: f32, s: f32, muted: bool, col: Color) {
    draw_triangle(vec2(cx - s * 0.1, cy - s * 0.4), vec2(cx - s * 0.1, cy + s * 0.4), vec2(cx - s * 0.5, cy), col);
    rounded_rect(Rect::new(cx - s * 0.55, cy - s * 0.18, s * 0.28, s * 0.36), 1.0, col);
    if muted {
        line(cx + s * 0.05, cy - s * 0.3, cx + s * 0.55, cy + s * 0.3, 2.5, col);
        line(cx + s * 0.05, cy + s * 0.3, cx + s * 0.55, cy - s * 0.3, 2.5, col);
    } else {
        for i in 0..2 {
            crate::ui::shapes::arc(cx + s * 0.05, cy, s * (0.25 + 0.2 * i as f32), 2.0, -0.7, 0.7, col);
        }
    }
}

pub fn mic_icon(cx: f32, cy: f32, s: f32, muted: bool, col: Color) {
    rounded_rect(Rect::new(cx - s * 0.16, cy - s * 0.45, s * 0.32, s * 0.55), s * 0.16, col);
    crate::ui::shapes::arc(cx, cy - s * 0.02, s * 0.3, 2.0, 0.2, std::f32::consts::PI - 0.2, col);
    line(cx, cy + s * 0.28, cx, cy + s * 0.45, 2.0, col);
    line(cx - s * 0.16, cy + s * 0.45, cx + s * 0.16, cy + s * 0.45, 2.0, col);
    if muted {
        line(cx - s * 0.42, cy + s * 0.42, cx + s * 0.42, cy - s * 0.42, 3.0, color([0xf0, 0x4a, 0x3a]));
    }
}

/// Round button; returns its rect.
pub fn round_button(cx: f32, cy: f32, rad: f32, fill: Color) -> Rect {
    circle(cx, cy, rad, fill);
    Rect::new(cx - rad, cy - rad, rad * 2.0, rad * 2.0)
}

pub fn level_color(f: f32) -> Color {
    if f < 0.6 {
        color([0x3d, 0xd6, 0x68])
    } else if f < 0.85 {
        color([0xf2, 0xc9, 0x3b])
    } else {
        color([0xf0, 0x4a, 0x3a])
    }
}

/// A level meter filling `r` (horizontal or vertical) with an optional peak-hold tick.
pub fn meter(cx: &DrawCtx, r: Rect, vertical: bool, level: f32, peak: Option<f32>) {
    rounded_rect(r, 2.0, cx.track());
    let l = level.clamp(0.0, 1.0);
    if l > 0.005 {
        let col = level_color(l);
        if vertical {
            let h = r.h * l;
            rounded_rect(Rect::new(r.x, r.bottom() - h, r.w, h), 2.0, col);
        } else {
            rounded_rect(Rect::new(r.x, r.y, r.w * l, r.h), 2.0, col);
        }
    }
    if let Some(p) = peak.filter(|p| *p > 0.02) {
        let p = p.clamp(0.0, 1.0);
        if vertical {
            let y = r.bottom() - r.h * p;
            line(r.x - 1.0, y, r.right() + 1.0, y, 2.0, cx.fg());
        } else {
            let x = r.x + r.w * p;
            line(x, r.y - 1.0, x, r.bottom() + 1.0, 2.0, cx.fg());
        }
    }
}

// ------------------------------------------------------------------ tap regions

/// Rectangles drawn this frame and what tapping them does.
#[derive(Default)]
pub struct Hits(Vec<(Rect, Action)>);

impl Hits {
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn add(&mut self, r: Rect, a: Action) {
        self.0.push((r, a));
    }
    pub fn at(&self, x: f32, y: f32) -> Option<Action> {
        self.0.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| a.clone())
    }
}

// ------------------------------------------------------------------ faders

/// One fader of a bank.
pub struct Fader {
    pub key: String,
    pub label: String,
    /// Position from the feed, `0..=1`.
    pub value: f32,
    pub muted: bool,
    /// `0..=1` level for the meter (`None` = no meter).
    pub peak: Option<f32>,
    pub scale: Scale,
    pub icon_mic: bool,
    /// Action sent while dragging; the value goes into `level_key` of `args`.
    pub action: &'static str,
    pub level_key: &'static str,
    pub args: Value,
    /// Action that toggles mute (`None` = no mute button).
    pub mute: Option<(&'static str, Value)>,
    /// A mark drawn on the track (the 0 dB line).
    pub centre: bool,
}

#[derive(Default)]
struct Dragging {
    key: String,
    value: f32,
    sent: f64,
}

/// State of a bank of faders: the drag, a short hold after release (so the value does not jump back
/// before the agent confirms) and the meter smoothing.
#[derive(Default)]
pub struct Bank {
    drag: Option<Dragging>,
    hold: Option<(String, f32, f64)>,
    meters: HashMap<String, (f32, f32)>,
    last: f64,
    pub hits: Hits,
}

/// Keep drawing while a level meter moves toward `target` or its peak mark falls.
pub fn meter_pace(level: f32, target: f32, peak: f32) {
    if (level - target).abs() > 0.01 || peak - level > 0.01 {
        pace::want(15.0);
    }
}

impl Bank {
    /// Draw `items` into `area` and handle dragging. `editable` = false draws them read only.
    pub fn draw(&mut self, cx: &DrawCtx, outer: Rect, area: Rect, w: &WidgetView, items: &[Fader], vertical: bool, meter_vertical: bool, editable: bool) {
        let dt = (w.time - self.last).clamp(0.0, 0.2) as f32;
        self.last = w.time;
        let with_mute = items.iter().any(|i| i.mute.is_some());
        let cells = bank_layout(area, items.len(), vertical, with_mute);
        for (it, c) in items.iter().zip(&cells) {
            // drag state
            let mut shown = it.value;
            if editable {
                if self.drag.is_none() && pressed_in(c.hit, outer) {
                    self.drag = Some(Dragging { key: it.key.clone(), value: it.value, sent: 0.0 });
                    capture::begin();
                }
                if let Some(d) = self.drag.as_mut().filter(|d| d.key == it.key) {
                    let (mx, my) = mouse_position();
                    d.value = if vertical {
                        track_value(my, c.track.y, c.track.h, true)
                    } else {
                        track_value(mx, c.track.x, c.track.w, false)
                    };
                    let up = !pointer_down();
                    // the outbox keeps only the newest position while one is on its way, so a
                    // slow monitor causes no backlog
                    if up || w.time - d.sent > 0.06 {
                        d.sent = w.time;
                        let mut args = it.args.clone();
                        args[it.level_key] = json!(it.scale.send(d.value));
                        capture::push(w.page, &w.widget.id, it.action, args);
                    }
                    shown = d.value;
                    if up {
                        self.hold = Some((it.key.clone(), d.value, w.time + 1.5));
                        self.drag = None;
                        capture::end();
                    }
                } else if let Some((k, v, until)) = &self.hold {
                    if *k == it.key && w.time < *until {
                        shown = *v;
                    }
                }
            }
            self.draw_one(cx, w, it, c, shown, vertical, meter_vertical, dt);
            if let (Some((name, args)), true) = (&it.mute, editable) {
                self.hits.add(c.mute, Action::with_args(*name, args.clone()));
            }
        }
        if cells.len() < items.len() {
            let more = format!("+{} more", items.len() - cells.len());
            text_right(cx, &more, area.x, area.y + 6.0, 11.0, area.w, Weight::Regular, cx.muted());
        }
    }

    fn draw_one(&mut self, cx: &DrawCtx, w: &WidgetView, it: &Fader, c: &super::model::Cell, shown: f32, vertical: bool, meter_vertical: bool, dt: f32) {
        let fill = if it.muted { cx.muted() } else { cx.accent() };
        if it.mute.is_some() {
            let m = round_button(c.mute.x + c.mute.w / 2.0, c.mute.y + c.mute.h / 2.0, c.mute.w / 2.0, if it.muted { crate::ui::icons::tile_fill(cx.track(), color([255,100,110]), 0.35) } else { cx.track() });
            let (mx, my) = (m.x + m.w / 2.0, m.y + m.h / 2.0);
            if it.icon_mic {
                mic_icon(mx, my, m.w * 0.62, it.muted, cx.fg());
            } else {
                speaker_icon(mx, my, m.w * 0.55, it.muted, cx.fg());
            }
        }
        let r = c.track;
        rounded_rect(r, if vertical { r.w / 2.0 } else { r.h / 2.0 }, cx.track());
        let f = shown.clamp(0.0, 1.0);
        if vertical {
            let h = (r.h * f).max(r.w);
            rounded_rect(Rect::new(r.x, r.bottom() - h, r.w, h), r.w / 2.0, fill);
            circle(r.x + r.w / 2.0, r.bottom() - h + r.w / 2.0, r.w * 0.55, cx.fg());
            if it.centre {
                line(r.x - 3.0, r.y + r.h / 2.0, r.right() + 3.0, r.y + r.h / 2.0, 1.5, cx.muted());
            }
        } else {
            let wd = (r.w * f).max(r.h);
            rounded_rect(Rect::new(r.x, r.y, wd, r.h), r.h / 2.0, fill);
            circle(r.x + wd - r.h / 2.0, r.y + r.h / 2.0, r.h * 0.85, cx.fg());
            if it.centre {
                line(r.x + r.w / 2.0, r.y - 3.0, r.x + r.w / 2.0, r.bottom() + 3.0, 1.5, cx.muted());
            }
        }
        if let Some(target) = it.peak {
            let e = self.meters.entry(it.key.clone()).or_insert((0.0, 0.0));
            e.0 = smooth(e.0, if it.muted { 0.0 } else { target }, dt);
            e.1 = hold(e.1, e.0, dt);
            meter_pace(e.0, if it.muted { 0.0 } else { target }, if meter_vertical { e.1 } else { e.0 });
            let (lv, pk) = *e;
            meter(cx, c.meter, vertical, lv, meter_vertical.then_some(pk));
        }
        let col = if it.muted { cx.muted() } else { cx.fg() };
        if vertical {
            text_center(cx, &it.label, c.label.x + c.label.w / 2.0, c.label.y + c.label.h / 2.0, 12.0, c.label.w, Weight::Bold, col);
            text_center(cx, &it.scale.text(shown), c.value.x + c.value.w / 2.0, c.value.y + c.value.h / 2.0, 12.0, c.value.w, Weight::Regular, cx.muted());
        } else {
            let compact = c.label.h < 16.0;
            let stacked = c.value.y > c.label.y;
            let name = if it.action == "brightness.set" && it.label.starts_with("Generic") {
                if crate::core::i18n::lang() == "ru" { "Внешний" } else { "External" }
            } else { &it.label };
            let size = cx.fonts.fit_size(name, if compact { 12.0 } else { 14.0 }, c.label.w, Weight::Bold).max(10.0);
            text_left(cx, name, c.label.x, c.label.y + c.label.h / 2.0, size, c.label.w, Weight::Bold, col);
            let txt = it.scale.text(shown);
            if stacked {
                text_left(cx, &txt, c.value.x, c.value.y + c.value.h / 2.0, 11.0, c.value.w, Weight::Regular, cx.muted());
            } else {
                text_right(cx, &txt, c.value.x, c.value.y + c.value.h / 2.0, if compact { 12.0 } else { 13.0 }, c.value.w, Weight::Regular, cx.muted());
            }
        }
        let _ = w;
    }
}
