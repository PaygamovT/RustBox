//! `onair`, `rules` and `games`.

use macroquad::prelude::*;
use serde_json::json;

use super::common::*;
use super::logic::{fps_class, onair_on};
use crate::core::layout::Rect;
use crate::ui::pace;
use crate::ui::shapes::{rounded_rect, sparkline};
use crate::ui::text::Weight;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("onair", || Box::new(OnAir));
    reg.register("rules", || Box::new(Rules::default()));
    reg.register("games", || Box::new(Games));
}

struct OnAir;

impl WidgetImpl for OnAir {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let source = w.opt_str("source").unwrap_or("both");
        let od = feed_data(w, "onair");
        let on = |k: &str| od.is_some_and(|d| d[k]["active"] == true);
        let obs = feed_data(w, "obs").is_some_and(|d| d["recording"] == true || d["streaming"] == true);
        let push = feed_data(w, "rulepush").is_some_and(|d| d["on"] == true);
        let lit = onair_on(source, on("mic"), on("camera"), obs, push);
        let r = rect.inset(4.0);
        // the light pulses a little while on
        if lit {
            pace::want(12.0);
        }
        let pulse = if lit { 0.85 + 0.15 * (w.time as f32 * 3.0).sin() } else { 1.0 };
        let fill = if lit { Color::new(C_RED.r * pulse, C_RED.g, C_RED.b, 1.0) } else { cx.track() };
        rounded_rect(r, cx.radius, fill);
        let text = w.opt_str("text").filter(|t| !t.is_empty()).unwrap_or("ON AIR");
        let col = if lit { C_WHITE } else { cx.muted() };
        let size = (r.h * 0.38).clamp(12.0, 34.0);
        text_fit_center(cx, text, r.x + r.w / 2.0, r.y + r.h / 2.0 - if r.h > 50.0 { 6.0 } else { 0.0 }, size, r.w - 12.0, Weight::Bold, col);
        if r.h > 50.0 {
            let sub = match (lit, source) {
                (true, _) => {
                    let apps: Vec<String> = ["mic", "camera"]
                        .iter()
                        .filter(|k| on(k))
                        .map(|k| (*k).to_string())
                        .collect();
                    if apps.is_empty() { "live".to_string() } else { apps.join(" + ") }
                }
                (false, _) if od.is_none() && source != "push" && source != "obs" => "waiting...".into(),
                _ => "off air".into(),
            };
            text_center(cx, &sub, r.x + r.w / 2.0, r.y + r.h / 2.0 + size * 0.75, 12.0, r.w - 12.0, Weight::Regular, if lit { C_WHITE } else { cx.muted() });
        }
    }
}

#[derive(Default)]
struct Rules {
    hits: Hits,
}

impl WidgetImpl for Rules {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let r = cx.inner(rect);
        let Some(d) = feed_data(w, "rules") else {
            return message(cx, r, &feed_error(w).unwrap_or_else(|| "Waiting for the PC...".into()));
        };
        let title = w.opt_str("title").unwrap_or("Rules");
        text_mid(cx, title, r.x, r.y + 9.0, 15.0, r.w - 90.0, Weight::Bold, cx.fg());
        let paused = d["paused_until"].is_number();
        let pb = Rect::new(r.right() - 84.0, r.y, 84.0, 24.0);
        button(cx, pb, if paused { "Resume" } else { "Pause 1 h" }, paused, true);
        self.hits.add(pb, Tap::Act(Action::with_args("rules.pause", json!({ "minutes": if paused { 0 } else { 60 } }))));
        let mut y = r.y + 30.0;
        let rules = d["rules"].as_array().cloned().unwrap_or_default();
        if rules.is_empty() {
            return message(cx, Rect::new(r.x, y, r.w, r.bottom() - y), "No rules. Add lines like: name | mic == true | push onair on");
        }
        for rule in &rules {
            if y + 24.0 > r.bottom() + 0.5 {
                break;
            }
            let err = rule["error"].as_str();
            let (col, label) = match (err, rule["active"] == true) {
                (Some(_), _) => (C_AMBER, rule["name"].as_str().unwrap_or("?").to_string()),
                (None, true) => (C_GREEN, rule["name"].as_str().unwrap_or("?").to_string()),
                (None, false) => (cx.muted(), rule["name"].as_str().unwrap_or("?").to_string()),
            };
            dot(r.x + 6.0, y + 11.0, 5.0, col);
            let state = if let Some(e) = err { e.to_string() } else if rule["active"] == true { "active".into() } else { String::new() };
            text_mid(cx, &label, r.x + 18.0, y + 11.0, 13.0, r.w * 0.5, Weight::Bold, cx.fg());
            if !state.is_empty() {
                text_right(cx, &state, r.right(), y + 11.0, 11.0, r.w * 0.45, Weight::Regular, if err.is_some() { C_AMBER } else { C_GREEN });
            }
            y += 26.0;
        }
        let events = d["events"].as_array().cloned().unwrap_or_default();
        if let Some(e) = events.first() {
            if y + 16.0 <= r.bottom() {
                text_mid(cx, e["text"].as_str().unwrap_or(""), r.x, r.bottom() - 7.0, 12.0, r.w, Weight::Regular, cx.muted());
            }
        }
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        match self.hits.at(pos.x, pos.y)? {
            Tap::Act(a) => Some(a.clone()),
            Tap::Local(..) => None,
        }
    }
}

struct Games;

fn num(v: &serde_json::Value, key: &str, unit: &str) -> String {
    v[key].as_f64().map(|n| format!("{n:.0}{unit}")).unwrap_or_else(|| "-".into())
}

impl WidgetImpl for Games {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let Some(d) = feed_data(w, "games") else {
            return message(cx, r, &feed_error(w).unwrap_or_else(|| "Waiting for the PC...".into()));
        };
        if d["active"] != true {
            let t = w.opt_str("title").filter(|t| !t.is_empty()).unwrap_or("Games");
            text_mid(cx, t, r.x, r.y + 9.0, 15.0, r.w, Weight::Bold, cx.fg());
            return message(cx, Rect::new(r.x, r.y + 24.0, r.w, r.h - 24.0), "No game is running. A collector writes games-live.json into the agent's data folder.");
        }
        let fps = d["fps"].as_f64().unwrap_or(0.0);
        let col = match fps_class(fps) {
            2 => C_GREEN,
            1 => C_AMBER,
            _ => C_RED,
        };
        let wide = r.w > r.h * 1.3;
        let big_w = if wide { r.w * 0.38 } else { r.w };
        text_mid(cx, d["game"].as_str().unwrap_or(""), r.x, r.y + 10.0, 15.0, r.w, Weight::Bold, cx.fg());
        let size = (r.h * if wide { 0.34 } else { 0.2 }).clamp(26.0, 80.0);
        cx.fonts.draw_fit(&format!("{fps:.0}"), r.x, r.y + 28.0 + size, size, big_w * 0.7, 0.0, Weight::Bold, col);
        text_mid(cx, "FPS", r.x + big_w * 0.7 + 4.0, r.y + 28.0 + size * 0.8, 13.0, 40.0, Weight::Regular, cx.muted());
        let mut y = r.y + 36.0 + size;
        let mut line = |cx: &DrawCtx, label: &str, value: String| {
            if y + 14.0 <= r.bottom() {
                text_mid(cx, label, r.x, y + 6.0, 12.0, big_w * 0.5, Weight::Regular, cx.muted());
                text_right(cx, &value, r.x + big_w, y + 6.0, 13.0, big_w * 0.5, Weight::Bold, cx.fg());
                y += 18.0;
            }
        };
        line(cx, "Frame time", format!("{:.1} ms", d["frame_ms"].as_f64().unwrap_or(0.0)));
        if w.opt_bool("lows", true) {
            line(cx, "1% low", num(d, "low1", ""));
            line(cx, "0.1% low", num(d, "low01", ""));
        }
        let hw = &d["hw"];
        if w.opt_bool("hardware", true) && hw.is_object() {
            for (k, v) in hw.as_object().into_iter().flatten().take(5) {
                let s = v.as_str().map(String::from).or_else(|| v.as_f64().map(|n| format!("{n:.0}"))).unwrap_or_default();
                line(cx, k, s);
            }
        }
        if w.opt_bool("chart", true) {
            let hist: Vec<f32> = d["hist"].as_array().into_iter().flatten().filter_map(|v| v.as_f64()).map(|v| v as f32).collect();
            let area = if wide { Rect::new(r.x + big_w + 12.0, r.y + 28.0, r.w - big_w - 12.0, r.h - 28.0) } else { Rect::new(r.x, y + 6.0, r.w, (r.bottom() - y - 6.0).max(0.0)) };
            if area.h > 20.0 && hist.len() > 1 {
                rounded_rect(area, 8.0, cx.track());
                let max = hist.iter().cloned().fold(30.0_f32, f32::max) * 1.1;
                let norm: Vec<f32> = hist.iter().map(|v| v / max).collect();
                sparkline(area.inset(6.0), &norm, 120, 2.0, col);
            }
        }
    }
}
