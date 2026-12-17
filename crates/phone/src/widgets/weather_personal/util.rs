//! Helpers shared by the widgets of this group.

use macroquad::prelude::Color;
use serde_json::{json, Value};

use crate::core::model::{parse_hex_color, ClockTime};
use crate::ui::shapes::color;
use crate::ui::text::Weight;
use crate::widgets::{DrawCtx, TapCtx, WidgetView};

/// `#rrggbb` option as a colour, or `fallback`.
pub fn hex_or(s: Option<&str>, fallback: [u8; 3]) -> Color {
    color(s.and_then(parse_hex_color).unwrap_or(fallback))
}

/// Readable text colour (dark or light) on top of `bg`.
pub fn on_color(bg: Color) -> Color {
    let l = 0.299 * bg.r + 0.587 * bg.g + 0.114 * bg.b;
    if l > 0.55 {
        Color::new(0.07, 0.08, 0.1, 1.0)
    } else {
        Color::new(0.97, 0.97, 0.98, 1.0)
    }
}

/// Today as `YYYY-MM-DD` (the "start fresh every day" key).
pub fn day_key(t: ClockTime) -> String {
    format!("{:04}-{:02}-{:02}", t.year, t.month, t.day)
}

/// Small muted title on the left and an optional note on the right (the original's `.w-title`).
/// Both are cut with an ellipsis instead of overlapping.
pub fn title_row(cx: &DrawCtx, r: crate::core::layout::Rect, title: &str, sub: &str) -> f32 {
    let size = 12.0;
    let tw = cx.fonts.width(title, size, Weight::Bold).min(r.w * 0.6);
    cx.fonts.draw_aligned(title, r.x, r.y + size, tw + 1.0, size, crate::ui::text::Align::Left, Weight::Bold, cx.muted());
    if !sub.is_empty() {
        let x = r.x + tw + 8.0;
        cx.fonts.draw_aligned(sub, x, r.y + size, (r.right() - x).max(0.0), size, crate::ui::text::Align::Right, Weight::Regular, cx.muted());
    }
    size + 6.0
}

/// Standard base64 decoding (padding optional, whitespace ignored).
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// A widget's user-data document with an optimistic local copy, so two taps in a row
/// (before the agent echoes the first write back) both count.
#[derive(Default)]
pub struct LocalDoc {
    doc: Option<Value>,
    base_rev: Option<u64>,
}

impl LocalDoc {
    /// The document to show now (`{}` when nothing was ever stored).
    pub fn current(&self, w: &WidgetView) -> Value {
        let rev = w.data.map(|d| d.rev);
        if let (Some(doc), true) = (&self.doc, self.base_rev == rev) {
            return doc.clone();
        }
        w.data.map_or_else(|| json!({}), |d| d.data.clone())
    }

    /// Store `doc` locally and send it to the agent.
    pub fn write(&mut self, cx: &mut TapCtx, doc: Value) {
        self.base_rev = cx.view.data.map(|d| d.rev);
        self.doc = Some(doc.clone());
        cx.put_data(doc);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips_the_agent_encoder_vectors() {
        assert_eq!(base64_decode("").unwrap(), b"");
        assert_eq!(base64_decode("Zg==").unwrap(), b"f");
        assert_eq!(base64_decode("Zm8=").unwrap(), b"fo");
        assert_eq!(base64_decode("Zm9vYmFy").unwrap(), b"foobar");
        assert_eq!(base64_decode("Zm9v\nYmFy").unwrap(), b"foobar");
        assert!(base64_decode("a$b").is_none());
    }

    #[test]
    fn day_key_is_zero_padded() {
        let t = ClockTime { year: 2026, month: 3, day: 7, weekday: 0, hour: 1, minute: 2, second: 3 };
        assert_eq!(day_key(t), "2026-03-07");
    }

    #[test]
    fn text_colour_contrasts() {
        assert!(on_color(Color::new(1.0, 0.9, 0.2, 1.0)).r < 0.2);
        assert!(on_color(Color::new(0.1, 0.1, 0.2, 1.0)).r > 0.8);
        assert_eq!(hex_or(Some("nope"), [1, 2, 3]), color([1, 2, 3]));
    }
}
