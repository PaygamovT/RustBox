//! `photos`: a slideshow fed by the agent (`photos:` folder feed or `immich:` album feed).
//! The agent picks the photo (one slot per `interval` seconds, so every phone shows the same one) and
//! sends it as a small base64 JPEG.

use super::util::base64_decode;
use crate::core::layout::Rect;
use crate::ui::image::ImageFit;
use crate::ui::shapes::with_alpha;
use crate::ui::text::{Align, Weight};
use crate::widgets::{DrawCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("photos", || Box::new(Photos::default()));
}

#[derive(Default)]
struct Photos {
    key: String,
}

impl WidgetImpl for Photos {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let ids = w.feed_ids();
        let msg = |cx: &DrawCtx, a: &str, b: &str| {
            cx.fonts.draw_aligned(a, r.x, r.y + r.h / 2.0, r.w, 14.0, Align::Center, Weight::Bold, cx.fg());
            cx.fonts.draw_aligned(b, r.x, r.y + r.h / 2.0 + 18.0, r.w, 12.0, Align::Center, Weight::Regular, cx.muted());
        };
        if ids.is_empty() {
            return msg(cx, "Photo frame", "Set a PC folder or an Immich album in the widget options");
        }
        let Some(ev) = ids.iter().filter_map(|id| w.feed(id)).next() else {
            return msg(cx, "Photo frame", "Loading...");
        };
        if !ev.ok {
            return msg(cx, "Photo frame", ev.error.as_deref().unwrap_or("Photos unavailable"));
        }
        let d = &ev.data;
        let (name, index) = (d["name"].as_str().unwrap_or(""), d["index"].as_u64().unwrap_or(0));
        let key = format!("photo:{}:{}:{}:{}", w.widget.id, index, name, d["jpeg"].as_str().map_or(0, str::len));
        if key != self.key {
            self.key = key.clone();
            if !cx.images.contains(&key) {
                let bytes = d["jpeg"].as_str().and_then(base64_decode).unwrap_or_default();
                cx.images.insert_bytes(&key, &bytes);
            }
        }
        let fit = if w.opt_str("fit") == Some("contain") { ImageFit::Contain } else { ImageFit::Cover };
        if !cx.images.draw(&key, rect, fit, macroquad::prelude::WHITE) {
            return msg(cx, "Photo frame", "The photo could not be shown");
        }
        if w.opt_bool("filename", false) && !name.is_empty() {
            let bar = Rect::new(rect.x, rect.bottom() - 24.0, rect.w, 24.0);
            macroquad::prelude::draw_rectangle(bar.x, bar.y, bar.w, bar.h, with_alpha([0, 0, 0], 0.55));
            cx.fonts
                .draw_aligned(name, bar.x + 8.0, bar.y + 16.0, bar.w - 16.0, 12.0, Align::Left, Weight::Regular, macroquad::prelude::WHITE);
        }
    }
}
