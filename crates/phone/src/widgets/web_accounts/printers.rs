//! `klipper`, `octoprint`, `bambu`: one card for all three printer feeds.

use serde_json::Value;

use super::util::*;
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, progress_bar};
use crate::ui::text::{Align, Weight};
use crate::widgets::{DrawCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("klipper", || Box::new(Printer { brand: "KLIPPER" }));
    reg.register("octoprint", || Box::new(Printer { brand: "OCTOPRINT" }));
    reg.register("bambu", || Box::new(Printer { brand: "BAMBU LAB" }));
}

struct Printer {
    brand: &'static str,
}

/// Friendly state text and whether the printer is working.
pub fn state_label(state: &str) -> (String, bool) {
    let s = state.to_ascii_lowercase();
    let (t, active) = match s.as_str() {
        "printing" | "running" => ("Printing", true),
        "paused" | "pause" => ("Paused", true),
        "standby" | "idle" | "operational" | "ready" => ("Idle", false),
        "complete" | "finish" | "finished" => ("Done", false),
        "cancelled" | "canceled" => ("Cancelled", false),
        "error" | "failed" => ("Error", false),
        _ => return (state.chars().take(1).flat_map(char::to_uppercase).chain(state.chars().skip(1)).collect(), s.starts_with("printing")),
    };
    (t.to_string(), active)
}

fn temp_text(t: &Value) -> String {
    let cur = t["cur"].as_f64().unwrap_or(0.0);
    match t["target"].as_f64().filter(|x| *x > 0.0) {
        Some(tg) => format!("{cur:.0}/{tg:.0}°"),
        None => format!("{cur:.0}°"),
    }
}

impl WidgetImpl for Printer {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let d = match feed(w, "Set the printer address and key") {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let name = w.opt_str("printer").map(str::trim).filter(|s| !s.is_empty()).unwrap_or(self.brand);
        let (label, active) = state_label(str_of(d, "state"));
        let temps = if w.opt_bool("temps", true) { d["temps"].as_array().cloned().unwrap_or_default() } else { Vec::new() };
        // the temperatures sit at the bottom; the other rows only use what is left above them
        let limit = r.bottom() - if temps.is_empty() { 0.0 } else { 30.0 };
        let mut y = r.y + title_row(cx, r, &name.to_uppercase(), "");
        let dot = match label.as_str() {
            "Error" => bad(),
            "Paused" => warn(),
            _ if active => good(),
            _ => cx.muted(),
        };
        circle(r.x + 5.0, y + 8.0, 4.5, dot);
        cx.fonts.draw_aligned(&label, r.x + 16.0, y + 14.0, r.w * 0.5, 15.0, Align::Left, Weight::Bold, cx.fg());
        if let Some(p) = d["progress"].as_f64() {
            cx.fonts.draw_aligned(&format!("{:.0}%", p * 100.0), r.x, y + 16.0, r.w, 20.0, Align::Right, Weight::Bold, cx.fg());
            y += 24.0;
            progress_bar(Rect::new(r.x, y, r.w, 7.0), p as f32, cx.track(), if active { cx.accent() } else { cx.muted() });
            y += 15.0;
        } else {
            y += 22.0;
        }
        if w.opt_bool("file", true) && !str_of(d, "file").is_empty() && y + 14.0 <= limit {
            cx.fonts.draw_aligned(str_of(d, "file"), r.x, y + 11.0, r.w, 12.0, Align::Left, Weight::Regular, cx.muted());
            y += 17.0;
        }
        if active && y + 14.0 <= limit {
            if let Some(rem) = d["remaining_s"].as_f64() {
                let fin = clock_after(w.now, rem);
                cx.fonts.draw_aligned(&format!("{} left · done {fin}", left(rem)), r.x, y + 12.0, r.w, 12.0, Align::Left, Weight::Regular, cx.fg());
                y += 17.0;
            }
        }
        if let (Some(l), Some(t)) = (d["layer"].as_u64(), d["total_layers"].as_u64()) {
            if t > 0 && y + 14.0 <= limit {
                cx.fonts.draw_aligned(&format!("Layer {l}/{t}"), r.x, y + 12.0, r.w, 12.0, Align::Left, Weight::Regular, cx.muted());
            }
        }
        if !temps.is_empty() {
            let n = temps.len().min(4);
            let cw = r.w / n as f32;
            for (i, t) in temps.iter().take(n).enumerate() {
                let x = r.x + cw * i as f32;
                cx.fonts.draw_aligned(str_of(t, "label"), x, r.bottom() - 15.0, cw - 4.0, 10.0, Align::Left, Weight::Regular, cx.muted());
                cx.fonts.draw_fit(&temp_text(t), x, r.bottom(), 13.0, cw - 4.0, 0.0, Weight::Bold, cx.fg());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn states_are_translated() {
        assert_eq!(state_label("printing"), ("Printing".into(), true));
        assert_eq!(state_label("RUNNING"), ("Printing".into(), true));
        assert_eq!(state_label("standby"), ("Idle".into(), false));
        assert_eq!(state_label("Printing from SD"), ("Printing from SD".into(), true));
        assert_eq!(state_label("offline").0, "Offline");
    }

    #[test]
    fn temperatures() {
        assert_eq!(temp_text(&json!({"cur": 215.4, "target": 220.0})), "215/220°");
        assert_eq!(temp_text(&json!({"cur": 24.0, "target": 0.0})), "24°");
    }
}
