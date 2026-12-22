//! Drawing helpers shared by the deck-streaming widgets.

use macroquad::prelude::*;
use serde_json::Value;

use super::calc::Pad;
use crate::core::layout::Rect;
use crate::ui::shapes::rounded_rect;
use crate::ui::text::Weight;
use crate::widgets::computer_apps::common::*;
use crate::widgets::{Action, DrawCtx, WidgetView};

pub const GAP: f32 = 6.0;

/// Draws the optional `title` option and returns the rest of the card.
pub fn header(cx: &DrawCtx, w: &WidgetView, r: Rect) -> Rect {
    let title = w.opt_str("title").unwrap_or("").trim();
    if title.is_empty() || r.h < 90.0 {
        return r;
    }
    text_mid(cx, title, r.x, r.y + 9.0, 14.0, r.w, Weight::Bold, cx.fg());
    Rect::new(r.x, r.y + 24.0, r.w, r.h - 24.0)
}

/// Data of the OBS deck feed when OBS answered; otherwise the message to show instead.
pub fn obs_data<'a>(cx: &DrawCtx, w: &'a WidgetView, r: Rect) -> Option<&'a Value> {
    let Some(d) = feed_data(w, "obsdeck") else {
        message(cx, r, &feed_error(w).unwrap_or_else(|| "Waiting for the PC...".into()));
        return None;
    };
    if d["connected"] != true {
        message(cx, r, d["error"].as_str().unwrap_or("OBS is not connected"));
        return None;
    }
    Some(d)
}

/// A tappable button. `confirm` makes it a two-tap button (the label becomes "Tap again" while armed).
#[allow(clippy::too_many_arguments)]
pub fn pad_button(cx: &DrawCtx, pad: &mut Pad, w: &WidgetView, r: Rect, label: &str, on: bool, enabled: bool, action: Action, confirm: Option<&str>) {
    if !enabled {
        button(cx, r, label, false, false);
        return;
    }
    let idx = pad.add(r, action, confirm);
    let armed = pad.is_armed(idx, w.time);
    let lit = on || armed || pad.is_flashing(idx, w.time);
    let text = if armed { "Tap again" } else { label };
    match crate::ui::icons::guess(label, "") {
        Some(icon) if r.h >= 32.0 => icon_button(cx, r, icon, text, lit),
        _ => button(cx, r, text, lit, true),
    }
}

/// Tinted button with a picture: above the label when there is room, else beside it.
fn icon_button(cx: &DrawCtx, r: Rect, icon: &str, label: &str, lit: bool) {
    use crate::ui::icons;
    let tint = icons::tint(icon).unwrap_or(cx.accent());
    rounded_rect(r, (r.h * 0.2).min(14.0), icons::tile_fill(cx.track(), tint, if lit { 0.6 } else { 0.2 }));
    let col = if lit { C_WHITE } else { tint };
    let mid = r.y + r.h / 2.0;
    if r.h >= 60.0 {
        let isz = (r.h * 0.38).clamp(18.0, 44.0);
        icons::draw(icon, r.x + r.w / 2.0, r.y + r.h * 0.38, isz, col);
        text_fit_center(cx, label, r.x + r.w / 2.0, r.y + r.h * 0.78, 15.0, r.w - 8.0, Weight::Bold, cx.fg());
        return;
    }
    let isz = (r.h * 0.46).clamp(14.0, 22.0);
    let size = cx.fonts.fit_size(label, 14.0, (r.w - isz - 18.0).max(10.0), Weight::Bold);
    let tw = cx.fonts.width(label, size, Weight::Bold);
    let x = r.x + (r.w - isz - 6.0 - tw) / 2.0;
    icons::draw(icon, x + isz / 2.0, mid, isz, col);
    text_mid(cx, label, x + isz + 6.0, mid, size, tw + 2.0, Weight::Bold, cx.fg());
}

/// Label and small second line inside a button-like tile.
pub fn tile(cx: &DrawCtx, r: Rect, label: &str, sub: &str, fill: Color, fg: Color) {
    rounded_rect(r, (r.h * 0.2).min(12.0), fill);
    let big = (r.h * 0.3).clamp(12.0, 22.0);
    if let Some(icon) = crate::ui::icons::guess(label, "").filter(|_| r.h >= 100.0) {
        let mid = r.x + r.w / 2.0;
        crate::ui::icons::draw(icon, mid, r.y + r.h * 0.3, (r.h * 0.26).min(40.0), fg);
        text_center(cx, label, mid, r.y + r.h * 0.6, big.min(18.0), r.w - 10.0, Weight::Bold, fg);
        text_center(cx, sub, mid, r.y + r.h * 0.8, 12.0, r.w - 10.0, Weight::Regular, fg);
    } else if r.h >= 54.0 && !sub.is_empty() {
        text_center(cx, label, r.x + r.w / 2.0, r.y + r.h * 0.38, big, r.w - 10.0, Weight::Bold, fg);
        text_center(cx, sub, r.x + r.w / 2.0, r.y + r.h * 0.72, 12.0, r.w - 10.0, Weight::Regular, fg);
    } else {
        text_center(cx, label, r.x + r.w / 2.0, r.y + r.h / 2.0, big.min(16.0), r.w - 10.0, Weight::Bold, fg);
    }
}
