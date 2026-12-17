//! `push`: shows a value sent with `POST /api/push/<key>` (or the messages of an ntfy topic) as a
//! big number, a gauge or a list.

use macroquad::prelude::Vec2;
use serde_json::Value;

use super::util::{draw_feed_state, feed_of, fmt_price, message, Feed, AMBER, DOWN_RED, UP_GREEN};
use crate::core::layout::Rect;
use crate::ui::shapes::{arc, color};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("push", || Box::new(Push));
}

/// What a pushed document is shown as.
#[derive(Debug, PartialEq)]
pub enum Shown {
    /// Nothing was pushed and there is no initial value.
    Empty,
    Big { value: String, title: Option<String>, unit: String },
    Gauge { value: f64, min: f64, max: f64, title: Option<String>, unit: String },
    /// `(label, value)` rows.
    List { title: Option<String>, rows: Vec<(String, String)> },
}

fn scalar_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => n.as_f64().map(|f| if f.fract() == 0.0 && f.abs() < 1e15 { format!("{}", f as i64) } else { fmt_price(f) }),
        Value::Bool(b) => Some(if *b { "yes".into() } else { "no".into() }),
        _ => None,
    }
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

fn rows_of(items: &[Value]) -> Vec<(String, String)> {
    items
        .iter()
        .filter_map(|i| match i {
            Value::Object(o) => {
                let label = ["label", "title", "name", "text", "message"].iter().find_map(|k| o.get(*k).and_then(scalar_text)).unwrap_or_default();
                let value = o.get("value").and_then(scalar_text).unwrap_or_default();
                (!label.is_empty() || !value.is_empty()).then_some((label, value))
            }
            other => scalar_text(other).map(|t| (t, String::new())),
        })
        .collect()
}

/// Decide how to show `data`. `opt_*` are the widget options (`style`, `unit`, `min`, `max`, `title`,
/// `initialValue`).
pub fn interpret(data: &Value, style: &str, unit: &str, min: f64, max: f64, title: &str, initial: &str) -> Shown {
    let opt_title = Some(title.to_string()).filter(|t| !t.is_empty());
    let unit_of = |o: Option<&Value>| o.and_then(scalar_text).filter(|u| !u.is_empty()).unwrap_or_else(|| unit.to_string());
    let (value, title, unit, min, max, rows) = match data {
        Value::Null => {
            return if initial.is_empty() {
                Shown::Empty
            } else {
                Shown::Big { value: initial.to_string(), title: opt_title, unit: unit.to_string() }
            };
        }
        Value::Object(o) => {
            if let Some(m) = o.get("messages").and_then(Value::as_array) {
                // ntfy: newest first, "title: message"
                let rows = m
                    .iter()
                    .map(|x| {
                        let t = x["title"].as_str().unwrap_or("");
                        let msg = x["message"].as_str().unwrap_or("");
                        (if t.is_empty() { msg.to_string() } else { t.to_string() }, if t.is_empty() { String::new() } else { msg.to_string() })
                    })
                    .collect();
                (Value::Null, opt_title.clone(), unit.to_string(), min, max, Some(rows))
            } else {
                let rows = o.get("items").and_then(Value::as_array).map(|a| rows_of(a));
                (
                    o.get("value").cloned().unwrap_or(Value::Null),
                    opt_title.clone().or_else(|| o.get("title").and_then(scalar_text).filter(|t| !t.is_empty())),
                    unit_of(o.get("unit")),
                    o.get("min").and_then(number).unwrap_or(min),
                    o.get("max").and_then(number).unwrap_or(max),
                    rows,
                )
            }
        }
        Value::Array(a) => (Value::Null, opt_title.clone(), unit.to_string(), min, max, Some(rows_of(a))),
        other => (other.clone(), opt_title.clone(), unit.to_string(), min, max, None),
    };
    let num = number(&value);
    let list = |rows: Vec<(String, String)>| Shown::List { title: title.clone(), rows };
    match (style, rows, num) {
        ("list", Some(rows), _) => list(rows),
        ("list", None, _) => list(scalar_text(&value).map(|v| (v, String::new())).into_iter().collect()),
        ("gauge", _, Some(n)) => Shown::Gauge { value: n, min, max, title, unit },
        (_, Some(rows), None) if !rows.is_empty() => list(rows),
        ("auto", _, Some(n)) if data.get("min").is_some() && data.get("max").is_some() => Shown::Gauge { value: n, min, max, title, unit },
        _ => match scalar_text(&value) {
            Some(text) => Shown::Big { value: text, title, unit },
            None => Shown::Empty,
        },
    }
}

struct Push;

impl WidgetImpl for Push {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let f = feed_of(w);
        if draw_feed_state(cx, rect, "Pushed value", "Set a key in the widget options", &f) {
            return;
        }
        let Feed::Data(d, _) = f else { return };
        let key = w.opt_str("key").unwrap_or("");
        let shown = interpret(
            &d["data"],
            w.opt_str("style").unwrap_or("auto"),
            w.opt_str("unit").unwrap_or(""),
            w.opt_f64("min", 0.0),
            w.opt_f64("max", 100.0),
            w.opt_str("title").unwrap_or(""),
            w.opt_str("initialValue").unwrap_or(""),
        );
        let r = cx.inner(rect);
        match shown {
            Shown::Empty => {
                let hint = if key.starts_with("ntfy") { "No messages yet".to_string() } else { format!("POST /api/push/{key}") };
                message(cx, rect, "Waiting for data", &hint);
            }
            Shown::Big { value, title, unit } => {
                let top = title_row(cx, r, title.as_deref());
                let area = Rect::new(r.x, r.y + top, r.w, r.h - top);
                let size = (area.h * 0.55).clamp(14.0, 56.0);
                let text = if unit.is_empty() { value } else { format!("{value} {unit}") };
                let lines = cx.fonts.wrap(&text, size.min(26.0), area.w, Weight::Bold);
                if text.chars().count() > 12 && lines.len() > 1 {
                    // long text: wrapped, smaller
                    let s = 17.0;
                    for (i, l) in cx.fonts.wrap(&text, s, area.w, Weight::Bold).iter().take(((area.h / (s + 4.0)) as usize).max(1)).enumerate() {
                        cx.fonts.draw_aligned(l, area.x, area.y + s + i as f32 * (s + 4.0), area.w, s, Align::Center, Weight::Bold, cx.fg());
                    }
                } else {
                    cx.fonts.draw_fit(&text, area.x + area.w / 2.0, area.y + area.h / 2.0 + size * 0.35, size, area.w, 0.5, Weight::Bold, cx.fg());
                }
            }
            Shown::Gauge { value, min, max, title, unit } => {
                let top = title_row(cx, r, title.as_deref());
                let area = Rect::new(r.x, r.y + top, r.w, r.h - top);
                let frac = if max > min { ((value - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 } as f32;
                let rad = (area.w.min(area.h * 1.7) / 2.0 - 6.0).max(10.0);
                let (cx0, cy0) = (area.x + area.w / 2.0, area.y + area.h * 0.5 + rad * 0.45);
                let (a0, a1) = (std::f32::consts::PI * 0.85, std::f32::consts::PI * 2.15);
                let th = (rad * 0.18).clamp(5.0, 14.0);
                arc(cx0, cy0, rad, th, a0, a1, cx.track());
                let col = if frac > 0.9 { color(DOWN_RED) } else if frac > 0.75 { color(AMBER) } else { color(UP_GREEN) };
                if frac > 0.0 {
                    arc(cx0, cy0, rad, th, a0, a0 + (a1 - a0) * frac, col);
                }
                let text = if unit.is_empty() { scalar_text(&Value::from(value)).unwrap_or_default() } else { format!("{} {unit}", scalar_text(&Value::from(value)).unwrap_or_default()) };
                cx.fonts.draw_fit(&text, cx0, cy0 + rad * 0.1, (rad * 0.7).clamp(12.0, 30.0), rad * 1.4, 0.5, Weight::Bold, cx.fg());
            }
            Shown::List { title, rows } => {
                let top = title_row(cx, r, title.as_deref());
                let size = 13.0;
                let n = (((r.h - top) / (size + 6.0)) as usize).max(1);
                for (i, (label, value)) in rows.iter().take(n).enumerate() {
                    let y = r.y + top + size + i as f32 * (size + 6.0);
                    let vw = if value.is_empty() { 0.0 } else { cx.fonts.width(value, size, Weight::Bold).min(r.w * 0.5) };
                    cx.fonts.draw_aligned(label, r.x, y, r.w - vw - 8.0, size, Align::Left, Weight::Regular, cx.fg());
                    if vw > 0.0 {
                        cx.fonts.draw_aligned(value, r.right() - vw, y, vw, size, Align::Right, Weight::Bold, cx.accent());
                    }
                }
            }
        }
    }
    fn on_tap(&mut self, _: &mut TapCtx, _: Rect, _: Vec2) -> Option<Action> {
        Some(Action::new("web.refresh"))
    }
}

/// Muted title at the top; returns the height used.
fn title_row(cx: &DrawCtx, r: Rect, title: Option<&str>) -> f32 {
    match title {
        Some(t) => {
            cx.fonts.draw_aligned(t, r.x, r.y + 11.0, r.w, 12.0, Align::Left, Weight::Bold, cx.muted());
            18.0
        }
        None => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn show(d: Value) -> Shown {
        interpret(&d, "auto", "", 0.0, 100.0, "", "")
    }

    #[test]
    fn scalars_objects_and_lists() {
        assert_eq!(show(json!(42)), Shown::Big { value: "42".into(), title: None, unit: "".into() });
        assert_eq!(show(json!("ok")), Shown::Big { value: "ok".into(), title: None, unit: "".into() });
        assert_eq!(show(json!(true)), Shown::Big { value: "yes".into(), title: None, unit: "".into() });
        assert_eq!(show(json!(12.5)), Shown::Big { value: "12.50".into(), title: None, unit: "".into() });
        assert_eq!(
            show(json!({"value": 7, "title": "Build", "unit": "min"})),
            Shown::Big { value: "7".into(), title: Some("Build".into()), unit: "min".into() }
        );
        assert_eq!(
            show(json!({"value": 30, "min": 0, "max": 60})),
            Shown::Gauge { value: 30.0, min: 0.0, max: 60.0, title: None, unit: "".into() }
        );
        assert_eq!(
            show(json!(["a", {"label": "b", "value": 2}, null])),
            Shown::List { title: None, rows: vec![("a".into(), "".into()), ("b".into(), "2".into())] }
        );
        assert_eq!(
            show(json!({"messages": [{"title": "NAS", "message": "disk full"}, {"message": "ok"}]})),
            Shown::List { title: None, rows: vec![("NAS".into(), "disk full".into()), ("ok".into(), "".into())] }
        );
        assert_eq!(show(Value::Null), Shown::Empty);
        assert_eq!(show(json!({})), Shown::Empty);
    }

    #[test]
    fn style_overrides_and_initial_value() {
        let g = interpret(&json!("55"), "gauge", "%", 0.0, 200.0, "CPU", "");
        assert_eq!(g, Shown::Gauge { value: 55.0, min: 0.0, max: 200.0, title: Some("CPU".into()), unit: "%".into() });
        // gauge needs a number: text stays a big value
        assert!(matches!(interpret(&json!("hi"), "gauge", "", 0.0, 1.0, "", ""), Shown::Big { .. }));
        assert!(matches!(interpret(&json!(3), "list", "", 0.0, 1.0, "", ""), Shown::List { rows, .. } if rows.len() == 1));
        assert!(matches!(interpret(&json!([1, 2]), "big", "", 0.0, 1.0, "", ""), Shown::List { .. }));
        assert_eq!(
            interpret(&Value::Null, "auto", "C", 0.0, 1.0, "T", "21.5"),
            Shown::Big { value: "21.5".into(), title: Some("T".into()), unit: "C".into() }
        );
        // the option title wins over the one in the data
        assert!(matches!(interpret(&json!({"value": 1, "title": "x"}), "auto", "", 0.0, 1.0, "mine", ""), Shown::Big { title: Some(t), .. } if t == "mine"));
    }
}
