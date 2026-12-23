use serde_json::Value;

use super::util::{feed, message, title_row, Feed};
use crate::core::layout::Rect;
use crate::ui::shapes::{line, with_alpha};
use crate::ui::text::{Align, Weight};
use crate::widgets::{DrawCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("truenas", || Box::new(Nas));
}
struct Nas;

impl WidgetImpl for Nas {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let data = match feed(
            w,
            "Set the NAS HTTPS address and API key in the widget settings",
        ) {
            Feed::Data(v) => v,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let host = w
            .opt_str("server")
            .filter(|s| !s.is_empty())
            .or_else(|| data["host"].as_str())
            .unwrap_or("NAS");
        let title = match w.opt_str("show").unwrap_or("overview") {
            "pools" => "Pools",
            "alerts" => "Alerts",
            "disks" => "Disks",
            "docker" => "Docker",
            _ => "Overview",
        };
        let mut y = r.y + title_row(cx, r, host, title);
        let rows = data["rows"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        if rows.is_empty() {
            return message(cx, rect, "Nothing to show", false);
        }
        let row_height = ((r.bottom() - y) / rows.len().min(4) as f32).clamp(28.0, 45.0);
        for row in rows {
            if y + row_height > r.bottom() + 1.0 {
                break;
            }
            let label = row.get("name").and_then(Value::as_str).unwrap_or("");
            let value = row.get("value").and_then(Value::as_str).unwrap_or("");
            let detail = row.get("detail").and_then(Value::as_str).unwrap_or("");
            let value_color = if matches!(value, "ONLINE" | "Healthy" | "RUNNING" | "running") {
                super::util::good()
            } else if matches!(value, "DEGRADED" | "Check pools" | "FAULTED") {
                super::util::warn()
            } else {
                cx.fg()
            };
            cx.fonts.draw_aligned(
                label,
                r.x,
                y + 12.0,
                r.w * 0.55,
                13.0,
                Align::Left,
                Weight::Bold,
                cx.fg(),
            );
            cx.fonts.draw_aligned(
                value,
                r.x + r.w * 0.55,
                y + 12.0,
                r.w * 0.45,
                12.0,
                Align::Right,
                Weight::Regular,
                value_color,
            );
            cx.fonts.draw_aligned(
                detail,
                r.x,
                y + 26.0,
                r.w,
                11.0,
                Align::Left,
                Weight::Regular,
                cx.muted(),
            );
            y += row_height;
            line(
                r.x,
                y - 2.0,
                r.right(),
                y - 2.0,
                1.0,
                with_alpha(w.pal.fg, 0.09),
            );
        }
    }
}
