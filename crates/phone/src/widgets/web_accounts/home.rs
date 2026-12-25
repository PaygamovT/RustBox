//! Home and messaging widgets: `ha`, `ha-voice`, `hadash`, `mqtt`.

use macroquad::prelude::Vec2;
use serde_json::{json, Value};

use super::util::*;
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, color, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::weather_personal::textinput;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("ha", || Box::new(Ha::default()));
    reg.register("ha-voice", || Box::new(Voice::default()));
    reg.register("hadash", || Box::new(Dash));
    reg.register("mqtt", || Box::new(Mqtt::default()));
}

fn title_of(w: &WidgetView, default: &str) -> String {
    w.opt_str("title").unwrap_or(default).trim().to_string()
}

// ---------------------------------------------------------------- ha

#[derive(Default)]
struct Ha {
    hits: Hits<String>,
}

/// Domains that can be switched from the phone (the agent re-checks).
pub fn switchable(domain: &str) -> bool {
    matches!(domain, "light" | "switch" | "input_boolean" | "fan" | "automation" | "scene" | "script" | "button" | "input_button" | "lock" | "cover")
}

pub fn is_on(domain: &str, state: &str) -> bool {
    match domain {
        "lock" => state == "unlocked",
        "cover" => state == "open" || state == "opening",
        _ => matches!(state, "on" | "home" | "open" | "playing" | "heat" | "cool"),
    }
}

/// Home Assistant's words for the usual states, in Russian.
fn state_ru(domain: &str, state: &str) -> Option<&'static str> {
    Some(match (domain, state) {
        ("lock", "locked") => "Закрыт",
        ("lock", "unlocked") => "Открыт",
        (_, "on") => "Вкл.",
        (_, "off") => "Выкл.",
        (_, "open") => "Открыто",
        (_, "closed") => "Закрыто",
        (_, "opening") => "Открывается",
        (_, "closing") => "Закрывается",
        (_, "home") => "Дома",
        (_, "not_home") => "Не дома",
        (_, "playing") => "Играет",
        (_, "paused") => "Пауза",
        (_, "idle") => "Ожидание",
        (_, "heat") => "Нагрев",
        (_, "cool") => "Охлаждение",
        (_, "unavailable") => "Нет связи",
        (_, "unknown") => "Неизвестно",
        (_, "missing") => "Не найдено",
        _ => return None,
    })
}

/// Text shown on a tile for a state.
pub fn state_text(e: &Value, ru: bool) -> String {
    let st = str_of(e, "state");
    if let Some(u) = e["unit"].as_str() {
        return format!("{st} {u}");
    }
    let dimmed = str_of(e, "domain") == "light" && e["brightness"].is_number();
    if let Some(text) = state_ru(str_of(e, "domain"), st).filter(|_| ru && !(dimmed && st == "on")) {
        return text.into();
    }
    match (str_of(e, "domain"), st) {
        ("light", "on") => e["brightness"].as_f64().map_or("On".into(), |b| format!("{b:.0}%")),
        (_, "on") => "On".into(),
        (_, "off") => "Off".into(),
        (_, "unavailable") => "n/a".into(),
        (_, "missing") => "missing".into(),
        (_, s) => {
            let mut c = s.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

impl WidgetImpl for Ha {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let d = match feed(w, "Add entities (one per line) and a token secret") {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let title = title_of(w, "Home");
        let mut y = r.y;
        if !title.is_empty() {
            y += title_row(cx, r, &title.to_uppercase(), "");
        }
        let ents = d["entities"].as_array().cloned().unwrap_or_default();
        let control = w.opt_bool("control", true);
        let cols = ((r.w / 118.0).floor() as usize).clamp(1, 6);
        let gap = 6.0;
        let tw = (r.w - gap * (cols as f32 - 1.0)) / cols as f32;
        let th = ((r.bottom() - y) / ((ents.len().div_ceil(cols)).max(1) as f32)).clamp(38.0, 56.0) - gap;
        for (i, e) in ents.iter().enumerate() {
            let (cx0, cy0) = (r.x + (i % cols) as f32 * (tw + gap), y + (i / cols) as f32 * (th + gap));
            if cy0 + th > r.bottom() + 1.0 {
                break;
            }
            let t = Rect::new(cx0, cy0, tw, th);
            let domain = str_of(e, "domain");
            let on = is_on(domain, str_of(e, "state"));
            let missing = str_of(e, "state") == "missing" || str_of(e, "state") == "unavailable";
            rounded_rect(t, 8.0, if on { cx.accent() } else { cx.track() });
            let fg = if on { color([255, 255, 255]) } else { cx.fg() };
            let sub = if on { color([235, 240, 255]) } else { cx.muted() };
            cx.fonts.draw_aligned(str_of(e, "label"), t.x + 8.0, t.y + th * 0.42, tw - 16.0, 13.0, Align::Left, if missing { Weight::Regular } else { Weight::Bold }, fg);
            cx.fonts.draw_aligned(&state_text(e, crate::core::i18n::is_ru()), t.x + 8.0, t.y + th * 0.78, tw - 16.0, 12.0, Align::Left, Weight::Regular, sub);
            if control && switchable(domain) && !missing {
                self.hits.add(t, str_of(e, "id").to_string());
            }
        }
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let id = self.hits.at(pos.x, pos.y)?;
        Some(Action::with_args("ha.call", json!({ "entity_id": id, "op": "toggle" })))
    }
}

// ---------------------------------------------------------------- ha-voice

#[derive(Clone)]
enum VoiceHit {
    Phrase(String),
    Type,
    Send,
}

#[derive(Default)]
struct Voice {
    hits: Hits<VoiceHit>,
}

impl WidgetImpl for Voice {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let d = match feed(w, "Set the Home Assistant address and token") {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let reachable = d["reachable"].as_bool().unwrap_or(false);
        let control = w.opt_bool("control", false);
        let note = if !reachable {
            "unreachable"
        } else if control {
            ""
        } else {
            "requests are off"
        };
        let mut y = r.y + title_row(cx, r, &title_of(w, "Home Assistant voice").to_uppercase(), note);
        // buttons (bottom)
        let bh = 24.0;
        let mut by = r.bottom() - bh;
        let draft = w.data.and_then(|x| x.data["text"].as_str()).unwrap_or("").to_string();
        if control {
            let mut x = r.x;
            let mut row_y = by;
            let mut pills: Vec<(String, VoiceHit)> = vec![("Type...".into(), VoiceHit::Type)];
            if !draft.is_empty() {
                pills.push(("Send".into(), VoiceHit::Send));
            }
            for p in w.opt_str("phrases").unwrap_or("").lines().map(str::trim).filter(|l| !l.is_empty()).take(6) {
                pills.push((p.to_string(), VoiceHit::Phrase(p.to_string())));
            }
            for (label, hit) in pills {
                let size = 11.0;
                let pw = (cx.fonts.width(&label, size, Weight::Bold) + 18.0).min(r.w);
                if x + pw > r.right() + 0.5 && x > r.x {
                    x = r.x;
                    row_y -= bh + 4.0;
                }
                let primary = matches!(hit, VoiceHit::Send);
                let (bg, fg) = if primary { (cx.accent(), color([255, 255, 255])) } else { (cx.track(), cx.fg()) };
                let rr = Rect::new(x, row_y, pw, bh);
                rounded_rect(rr, bh / 2.0, bg);
                cx.fonts.draw_aligned(&label, x, row_y + bh / 2.0 + 4.0, pw, size, Align::Center, Weight::Bold, fg);
                self.hits.add(rr, hit);
                x += pw + 6.0;
            }
            by = row_y;
        }
        // conversation
        let last = &d["last"];
        let area = Rect::new(r.x, y, r.w, (by - y - 4.0).max(0.0));
        if !draft.is_empty() && control {
            cx.fonts.draw_aligned(&format!("Draft: {draft}"), area.x, y + 12.0, area.w, 12.0, Align::Left, Weight::Regular, cx.muted());
            y += 18.0;
        }
        if last.is_object() {
            cx.fonts.draw_aligned(&format!("You: {}", str_of(last, "text")), area.x, y + 13.0, area.w, 13.0, Align::Left, Weight::Bold, cx.fg());
            let lines = cx.fonts.wrap(str_of(last, "reply"), 14.0, area.w, Weight::Regular);
            let room = ((by - y - 30.0) / 18.0).max(0.0) as usize;
            for (i, l) in lines.iter().take(room).enumerate() {
                cx.fonts.draw_aligned(l, area.x, y + 34.0 + i as f32 * 18.0, area.w, 14.0, Align::Left, Weight::Regular, cx.accent());
            }
        } else {
            cx.fonts.draw_aligned(if control { "Ask Home Assistant..." } else { "Turn on requests in the widget options" }, area.x, y + 16.0, area.w, 13.0, Align::Left, Weight::Regular, cx.muted());
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        match self.hits.at(pos.x, pos.y)? {
            VoiceHit::Phrase(p) => Some(Action::with_args("ha.voice", json!({ "text": p }))),
            VoiceHit::Send => {
                let text = cx.view.data.and_then(|d| d.data["text"].as_str()).unwrap_or("").to_string();
                (!text.is_empty()).then(|| Action::with_args("ha.voice", json!({ "text": text })))
            }
            VoiceHit::Type => {
                textinput::open(textinput::Request {
                    page: cx.view.page.to_string(),
                    widget: cx.view.widget.id.clone(),
                    title: "Ask Home Assistant".into(),
                    text: String::new(),
                    multiline: false,
                    max_len: 300,
                    finish: Box::new(|t| json!({ "text": t })),
                });
                None
            }
        }
    }
}

// ---------------------------------------------------------------- hadash

struct Dash;

impl WidgetImpl for Dash {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let d = match feed(w, "Set the Home Assistant address") {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let up = d["reachable"].as_bool().unwrap_or(false);
        let mut y = r.y + title_row(cx, r, "HOME ASSISTANT", "");
        circle(r.x + 6.0, y + 12.0, 5.0, if up { good() } else { bad() });
        cx.fonts.draw_aligned(if up { "Online" } else { "Unreachable" }, r.x + 18.0, y + 17.0, r.w - 18.0, 16.0, Align::Left, Weight::Bold, cx.fg());
        y += 30.0;
        cx.fonts.draw_aligned(str_of(d, "host"), r.x, y + 12.0, r.w, 12.0, Align::Left, Weight::Regular, cx.muted());
        y += 20.0;
        let dash = w.opt_str("dashboard").unwrap_or("");
        if !dash.is_empty() {
            cx.fonts.draw_aligned(&format!("Dashboard: {dash}"), r.x, y + 12.0, r.w, 12.0, Align::Left, Weight::Regular, cx.muted());
            y += 20.0;
        }
        cx.fonts.draw_aligned("This panel cannot show web pages; open the dashboard in a browser.", r.x, y + 12.0, r.w, 11.0, Align::Left, Weight::Regular, cx.muted());
    }
}

// ---------------------------------------------------------------- mqtt

#[derive(Default)]
struct Mqtt {
    hits: Hits<String>,
}

/// `(id, label)` of the widget's action lines.
pub fn action_labels(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.splitn(5, '|').map(str::trim).collect();
            (f.len() >= 4 && !f[0].is_empty()).then(|| (f[0].to_string(), if f[1].is_empty() { f[0].to_string() } else { f[1].to_string() }))
        })
        .collect()
}

impl WidgetImpl for Mqtt {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let d = match feed(w, "Set the broker and subscriptions (key=topic)") {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let connected = d["connected"].as_bool().unwrap_or(false);
        let mut y = r.y + title_row(cx, r, &title_of(w, "MQTT").to_uppercase(), if connected { "connected" } else { "offline" });
        if let Some(e) = d["error"].as_str().filter(|_| !connected) {
            cx.fonts.draw_aligned(e, r.x, y + 12.0, r.w, 11.0, Align::Left, Weight::Regular, bad());
            y += 18.0;
        }
        let keys = w.opt_str("keys").unwrap_or("");
        let vals = d["values"].as_object().cloned().unwrap_or_default();
        let control = w.opt_bool("control", false);
        let actions = if control { action_labels(w.opt_str("actions").unwrap_or("")) } else { Vec::new() };
        let bottom = if actions.is_empty() { r.bottom() } else { r.bottom() - 30.0 };
        let mut n = 0;
        for (k, v) in &vals {
            if !in_filter(keys, k) {
                continue;
            }
            if y + 20.0 > bottom + 1.0 {
                break;
            }
            n += 1;
            cx.fonts.draw_aligned(k, r.x, y + 14.0, r.w * 0.42, 12.0, Align::Left, Weight::Regular, cx.muted());
            cx.fonts.draw_aligned(str_of(v, "value"), r.x + r.w * 0.44, y + 14.0, r.w * 0.56, 14.0, Align::Right, Weight::Bold, cx.fg());
            y += 22.0;
        }
        if n == 0 {
            cx.fonts.draw_aligned("Waiting for messages...", r.x, y + 14.0, r.w, 12.0, Align::Left, Weight::Regular, cx.muted());
        }
        let mut x = r.x;
        for (id, label) in actions.iter().take(6) {
            let pw = (cx.fonts.width(label, 11.0, Weight::Bold) + 20.0).min(r.w);
            if x + pw > r.right() + 0.5 {
                break;
            }
            let rr = Rect::new(x, r.bottom() - 26.0, pw, 26.0);
            rounded_rect(rr, 13.0, cx.accent());
            cx.fonts.draw_aligned(label, x, r.bottom() - 9.0, pw, 11.0, Align::Center, Weight::Bold, color([255, 255, 255]));
            self.hits.add(rr, id.clone());
            x += pw + 6.0;
        }
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let id = self.hits.at(pos.x, pos.y)?;
        Some(Action::with_args("mqtt.publish", json!({ "id": id })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_text_and_state() {
        let both = |e: Value| [false, true].map(|ru| state_text(&e, ru));
        assert_eq!(both(json!({"domain": "light", "state": "on", "brightness": 50.0})), ["50%", "50%"]);
        assert_eq!(both(json!({"domain": "light", "state": "on"})), ["On", "Вкл."]);
        assert_eq!(both(json!({"domain": "sensor", "state": "21.5", "unit": "°C"})), ["21.5 °C", "21.5 °C"]);
        assert_eq!(both(json!({"domain": "switch", "state": "off"})), ["Off", "Выкл."]);
        assert_eq!(both(json!({"domain": "lock", "state": "locked"})), ["Locked", "Закрыт"]);
        assert_eq!(both(json!({"domain": "select", "state": "eco"})), ["Eco", "Eco"]);
        assert!(is_on("lock", "unlocked") && !is_on("lock", "locked"));
        assert!(is_on("cover", "open") && !is_on("sensor", "21"));
        assert!(switchable("light") && !switchable("sensor") && !switchable("climate"));
    }

    #[test]
    fn mqtt_action_lines() {
        assert_eq!(action_labels("a|Alpha|t|p|1\nb||t|p\nshort|x\n"), [("a".into(), "Alpha".into()), ("b".into(), "b".into())]);
    }
}
