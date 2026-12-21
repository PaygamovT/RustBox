//! Widget `plugin`: draws the JSON that a plugin feed returns (`docs/PLUGINS.md`). The shape is
//! recognised by its keys: `html` (summary + tap opens the text panel), `items`, `percent`,
//! `value`, `text`; `error` is shown in red. Tapping runs the widget's `tap` action.

use macroquad::prelude::Vec2;
use serde_json::{json, Value};

use crate::core::layout::Rect;
use crate::ui::shapes::{color, progress_bar};
use crate::ui::text::{Align, Weight};
use crate::widgets::ai_code::common::{feed_or_message, message, GOOD, WARN};
use crate::widgets::web_public::html_lines;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("plugin", || Box::new(Plugin));
}

struct Plugin;

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        o => o.to_string().trim_matches('"').to_string(),
    }
}

impl WidgetImpl for Plugin {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let feed = match feed_or_message(w) {
            Ok(f) => f,
            Err(m) => {
                let m = if w.opt_str("plugin").unwrap_or("").is_empty() { "Set the plugin and widget ids in the options".to_string() } else { m };
                return message(cx, r, &m, cx.muted());
            }
        };
        let name = feed["name"].as_str().unwrap_or("Plugin");
        let d = &feed["data"];
        let head = d["label"].as_str().or_else(|| d["title"].as_str()).unwrap_or(name);
        cx.fonts.draw_aligned(&head.to_uppercase(), r.x, r.y + 11.0, r.w, 11.0, Align::Left, Weight::Bold, cx.muted());
        let body = Rect::new(r.x, r.y + 18.0, r.w, r.h - 18.0);
        if let Some(e) = d["error"].as_str() {
            return message(cx, body, e, color([230, 90, 90]));
        }
        if let Some(h) = d["html"].as_str() {
            let lines = html_lines(h);
            let mut y = body.y + 14.0;
            for l in lines.iter().take(((body.h - 16.0) / 17.0) as usize) {
                let (size, wt) = if l.level > 0 { (14.0, Weight::Bold) } else { (13.0, Weight::Regular) };
                cx.fonts.draw_aligned(&l.text, body.x, y, body.w, size, Align::Left, wt, cx.fg());
                y += 17.0;
            }
            cx.fonts.draw_aligned("tap to open", body.x, body.bottom() - 2.0, body.w, 10.0, Align::Right, Weight::Regular, cx.muted());
        } else if let Some(items) = d["items"].as_array() {
            let mut y = body.y;
            for it in items {
                let (t, sub, level) = match it {
                    Value::Object(_) => (text(&it["text"]), text(&it["sub"]), it["level"].as_str().unwrap_or("")),
                    o => (text(o), String::new(), ""),
                };
                let col = match level {
                    "error" => color([230, 90, 90]),
                    "warn" => color(WARN),
                    "ok" => color(GOOD),
                    _ => cx.fg(),
                };
                let rh = if sub.is_empty() { 20.0 } else { 34.0 };
                if y + rh > body.bottom() + 1.0 {
                    break;
                }
                cx.fonts.draw_aligned(&t, body.x, y + 14.0, body.w, 13.0, Align::Left, Weight::Bold, col);
                if !sub.is_empty() {
                    cx.fonts.draw_aligned(&sub, body.x, y + 28.0, body.w, 11.0, Align::Left, Weight::Regular, cx.muted());
                }
                y += rh;
            }
        } else if let Some(p) = d["percent"].as_f64() {
            let bar = Rect::new(body.x, body.y + body.h / 2.0 - 5.0, body.w, 10.0);
            progress_bar(bar, (p / 100.0).clamp(0.0, 1.0) as f32, cx.track(), cx.accent());
            let t = d["text"].as_str().map(String::from).unwrap_or_else(|| format!("{p:.0}%"));
            cx.fonts.draw_aligned(&t, body.x, bar.y - 8.0, body.w, 20.0, Align::Center, Weight::Bold, cx.fg());
        } else if !d["value"].is_null() {
            let v = format!("{} {}", text(&d["value"]), text(&d["unit"]));
            cx.fonts.draw_fit(v.trim(), body.x + body.w / 2.0, body.y + body.h * 0.55, (body.h * 0.5).clamp(16.0, 40.0), body.w, 0.5, Weight::Bold, cx.fg());
            if let Some(s) = d["sub"].as_str() {
                cx.fonts.draw_aligned(s, body.x, body.bottom() - 2.0, body.w, 11.0, Align::Center, Weight::Regular, cx.muted());
            }
        } else if let Some(t) = d["text"].as_str() {
            let size = 13.0;
            for (i, l) in cx.fonts.wrap(t, size, body.w, Weight::Regular).iter().take(((body.h / (size * 1.35)) as usize).max(1)).enumerate() {
                cx.fonts.draw_aligned(l, body.x, body.y + size + i as f32 * size * 1.35, body.w, size, Align::Left, Weight::Regular, cx.fg());
            }
        } else {
            message(cx, body, "The plugin returned nothing to show", cx.muted());
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _: Rect, _: Vec2) -> Option<Action> {
        let feed = cx.view.first_feed_data()?;
        if let Some(h) = feed["data"]["html"].as_str() {
            cx.open_panel(feed["name"].as_str().unwrap_or("Plugin"), h);
            return None;
        }
        let tap = feed["tap"].as_str().filter(|t| !t.is_empty())?;
        Some(Action::with_args("plugin.run", json!({ "id": tap })))
    }
}
