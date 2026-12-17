//! `demo-counter`: draws feed `demo` (`{n, t}`) and bumps it on tap. Exists to
//! test the platform (feeds, actions, taps) end to end.

use macroquad::prelude::Vec2;
use super::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};
use crate::core::layout::Rect;
use crate::ui::shapes::rounded_rect;
use crate::ui::text::Weight;

/// Registers `demo-counter`.
pub fn register(reg: &mut WidgetRegistry) {
    reg.register("demo-counter", || Box::new(DemoCounter));
}

struct DemoCounter;

impl WidgetImpl for DemoCounter {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        cx.fonts
            .draw_fit("Demo counter", r.x, r.y + 12.0, 12.0, r.w, 0.0, Weight::Regular, cx.muted());
        let (text, col) = match w.first_feed() {
            Some(f) if f.ok => (
                f.data["n"].as_i64().map_or("?".to_string(), |n| n.to_string()),
                cx.fg(),
            ),
            Some(f) => (f.error.clone().unwrap_or_else(|| "error".into()), cx.muted()),
            None => ("...".to_string(), cx.muted()),
        };
        let size = cx.fonts.fit_size(&text, (r.h * 0.5).clamp(16.0, 80.0), r.w, Weight::Bold);
        cx.fonts
            .draw(&text, r.x, r.y + r.h * 0.62 + size * 0.2, size, Weight::Bold, col);
        let hint = Rect::new(r.x, r.bottom() - 6.0, r.w, 4.0);
        rounded_rect(hint, 2.0, cx.accent());
        cx.fonts
            .draw_fit("tap to bump", r.right(), r.y + 12.0, 11.0, r.w * 0.5, 1.0, Weight::Regular, cx.muted());
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, _pos: Vec2) -> Option<Action> {
        Some(Action::new("demo.bump"))
    }
}
