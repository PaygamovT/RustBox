//! Drawing helpers shared by the system widgets.

use macroquad::prelude::Color;

use crate::core::layout::Rect;
use crate::ui::shapes::{color, rounded_rect};
use crate::ui::text::Weight;
use crate::widgets::DrawCtx;

pub const WARN: [u8; 3] = [0xff, 0xb0, 0x3b];
pub const ERR: [u8; 3] = [0xff, 0x5c, 0x5c];
pub const OK: [u8; 3] = [0x4c, 0xd9, 0x7a];

/// Series colour `i` of the theme palette.
pub fn series(cx: &DrawCtx, i: usize) -> Color {
    color(cx.pal.series(i))
}

/// `base`, amber (level 1) or red (level 2).
pub fn leveled(base: Color, level: u8) -> Color {
    match level {
        0 => base,
        1 => color(WARN),
        _ => color(ERR),
    }
}

/// Small text size relative to the widget height (`9..=15`).
pub fn small(r: Rect) -> f32 {
    (r.h * 0.13).clamp(9.0, 15.0)
}

/// A pill button with a centred label; returns its rect for hit testing.
pub fn pill(cx: &DrawCtx, r: Rect, label: &str, fill: Color, text: Color) {
    rounded_rect(r, r.h / 2.0, fill);
    let size = cx.fonts.fit_size(label, (r.h * 0.5).clamp(9.0, 15.0), r.w - 8.0, Weight::Bold);
    let w = cx.fonts.width(label, size, Weight::Bold);
    cx.fonts.draw(label, r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + size * 0.35, size, Weight::Bold, text);
}

/// Text with its baseline vertically centred on `mid`.
#[allow(clippy::too_many_arguments)]
pub fn text_mid(cx: &DrawCtx, text: &str, x: f32, mid: f32, size: f32, max_w: f32, anchor: f32, weight: Weight, col: Color) {
    cx.fonts.draw_fit(text, x, mid + size * 0.35, size, max_w, anchor, weight, col);
}

#[allow(clippy::too_many_arguments)]
/// Value text followed by a smaller unit; returns the total width drawn.
pub fn value_unit(cx: &DrawCtx, value: &str, unit: &str, x: f32, base: f32, size: f32, max_w: f32, col: Color) -> f32 {
    let unit_size = (size * 0.42).max(9.0);
    let unit_w = if unit.is_empty() { 0.0 } else { cx.fonts.width(unit, unit_size, Weight::Regular) + 4.0 };
    let s = cx.fonts.fit_size(value, size, (max_w - unit_w).max(10.0), Weight::Bold);
    cx.fonts.draw(value, x, base, s, Weight::Bold, col);
    let w = cx.fonts.width(value, s, Weight::Bold);
    if !unit.is_empty() {
        cx.fonts.draw(unit, x + w + 4.0, base, unit_size, Weight::Regular, cx.muted());
    }
    w + unit_w
}

/// Which rows are visible: `per_page` rows per page, `page` clamped to the last one.
pub fn paging(total: usize, per_page: usize, page: usize) -> (usize, usize, usize) {
    let per = per_page.max(1);
    let pages = total.div_ceil(per).max(1);
    let page = page.min(pages - 1);
    (page * per, ((page + 1) * per).min(total), pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paging_bounds() {
        assert_eq!(paging(10, 4, 0), (0, 4, 3));
        assert_eq!(paging(10, 4, 2), (8, 10, 3));
        assert_eq!(paging(10, 4, 9), (8, 10, 3));
        assert_eq!(paging(0, 4, 3), (0, 0, 1));
        assert_eq!(paging(3, 0, 0), (0, 1, 3));
    }
}
