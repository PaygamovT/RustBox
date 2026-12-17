//! `steam` (friends), `steam-activity` and `steam-library`.

use macroquad::prelude::*;
use serde_json::{json, Value};

use super::common::*;
use super::logic::{ago, grid_rows, order_games};
use crate::core::layout::Rect;
use crate::ui::shapes::rounded_rect;
use crate::ui::text::Weight;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("steam", || Box::new(Friends));
    reg.register("steam-activity", || Box::new(Activity));
    reg.register("steam-library", || Box::new(Library::default()));
}

fn status_color(s: &str) -> Color {
    match s {
        "playing" => C_GREEN,
        "online" | "play" | "trade" => C_BLUE,
        "away" | "snooze" | "busy" => C_AMBER,
        _ => Color::new(0.5, 0.5, 0.55, 1.0),
    }
}

fn setup_hint(w: &WidgetView) -> String {
    if w.opt_str("steam_id").unwrap_or("").is_empty() {
        "Enter your Steam id in the widget settings".into()
    } else {
        feed_error(w).unwrap_or_else(|| "Waiting for Steam...".into())
    }
}

struct Friends;

impl WidgetImpl for Friends {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let Some(d) = feed_data(w, "steam") else {
            return message(cx, r, &setup_hint(w));
        };
        let show_off = w.opt_bool("offline", false);
        let now_s = w.first_feed().map(|f| f.t / 1000).unwrap_or(0).max(0) as u64;
        let friends: Vec<&Value> = d["friends"].as_array().into_iter().flatten().filter(|f| show_off || f["status"] != "offline").collect();
        if friends.is_empty() {
            return message(cx, r, "No friends online");
        }
        let row_h = if r.h > 200.0 { 40.0 } else { 32.0 };
        let mut y = r.y;
        for (i, f) in friends.iter().enumerate() {
            if y + row_h > r.bottom() + 0.5 {
                let left = friends.len() - i;
                if y + 12.0 <= r.bottom() {
                    text_mid(cx, &format!("+{left} more"), r.x, y + 6.0, 11.0, r.w, Weight::Regular, cx.muted());
                }
                break;
            }
            let name = f["name"].as_str().unwrap_or("?");
            let st = f["status"].as_str().unwrap_or("offline");
            avatar(cx, r.x + row_h / 2.0 - 2.0, y + row_h / 2.0, row_h * 0.36, name);
            dot(r.x + row_h * 0.78, y + row_h * 0.78, 4.5, status_color(st));
            let sub = match (f["game"].as_str(), st) {
                (Some(g), _) => format!("Playing {g}"),
                (None, "offline") => {
                    let t = f["last_logoff"].as_u64().unwrap_or(0);
                    if t > 0 && now_s > t { format!("Last seen {}", ago(now_s - t)) } else { "Offline".into() }
                }
                (None, s) => {
                    let mut c = s.chars();
                    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
                }
            };
            let tx = r.x + row_h + 4.0;
            let sub_col = if f["game"].is_string() { C_GREEN } else { cx.muted() };
            text_mid(cx, name, tx, y + row_h * 0.32, 14.0, r.w - (tx - r.x), Weight::Bold, cx.fg());
            text_mid(cx, &sub, tx, y + row_h * 0.72, 12.0, r.w - (tx - r.x), Weight::Regular, sub_col);
            y += row_h;
        }
    }
}

struct Activity;

impl WidgetImpl for Activity {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let Some(d) = feed_data(w, "steam-activity") else {
            return message(cx, r, &setup_hint(w));
        };
        let events = d["events"].as_array().cloned().unwrap_or_default();
        if events.is_empty() {
            return message(cx, r, "Nothing yet. Alerts appear when friends come online, start a game or leave.");
        }
        let now = w.first_feed().map(|f| f.t).unwrap_or(0).max(0) as u64;
        let mut y = r.y;
        for e in events {
            if y + 30.0 > r.bottom() + 0.5 {
                break;
            }
            let kind = e["kind"].as_str().unwrap_or("");
            let col = match kind {
                "play" => C_GREEN,
                "online" => C_BLUE,
                "stop" => C_AMBER,
                _ => Color::new(0.5, 0.5, 0.55, 1.0),
            };
            dot(r.x + 6.0, y + 12.0, 4.5, col);
            text_mid(cx, e["text"].as_str().unwrap_or(""), r.x + 18.0, y + 10.0, 13.0, r.w - 18.0, Weight::Regular, cx.fg());
            let t = e["t"].as_u64().unwrap_or(0);
            if now > t {
                text_mid(cx, &ago((now - t) / 1000), r.x + 18.0, y + 24.0, 11.0, r.w - 18.0, Weight::Regular, cx.muted());
            }
            y += 32.0;
        }
    }
}

#[derive(Default)]
struct Library {
    hits: Hits,
    /// App id tapped once (the "ask before starting" confirmation) and when.
    armed: Option<(u64, f64)>,
}

impl WidgetImpl for Library {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let r = cx.inner(rect);
        let Some(d) = feed_data(w, "steam-library") else {
            return message(cx, r, &feed_error(w).unwrap_or_else(|| "Reading the library...".into()));
        };
        if d["supported"] == false {
            return message(cx, r, "Steam is not installed on this PC");
        }
        let favs: Vec<String> = w.options().get("favorites").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
        let games = d["games"].as_array().cloned().unwrap_or_default();
        let shown = order_games(&games, &favs, w.opt_bool("onlyFavorites", false), w.opt_f64("limit", 8.0) as usize);
        let mut top = r.y;
        let title = w.opt_str("title").unwrap_or("");
        if !title.is_empty() {
            text_mid(cx, title, r.x, r.y + 9.0, 14.0, r.w, Weight::Bold, cx.fg());
            top += 22.0;
        }
        if shown.is_empty() {
            return message(cx, Rect::new(r.x, top, r.w, r.bottom() - top), "No games found");
        }
        let cols = ((r.w / 120.0).floor() as usize).clamp(1, 4);
        let rows = grid_rows(shown.len(), cols);
        let gap = 6.0;
        let tw = (r.w - gap * (cols as f32 - 1.0)) / cols as f32;
        let th = ((r.bottom() - top - gap * (rows as f32 - 1.0)) / rows as f32).clamp(34.0, 90.0);
        let allow = w.opt_bool("allowLaunch", false);
        for (i, g) in shown.iter().enumerate() {
            let t = Rect::new(r.x + (i % cols) as f32 * (tw + gap), top + (i / cols) as f32 * (th + gap), tw, th);
            if t.bottom() > r.bottom() + 0.5 {
                break;
            }
            let name = g["name"].as_str().unwrap_or("?");
            let id = g["appid"].as_u64().unwrap_or(0);
            let armed = self.armed.is_some_and(|(a, at)| a == id && w.time - at < 4.0);
            rounded_rect(t, 8.0, if armed { cx.accent() } else { cx.track() });
            avatar(cx, t.x + 18.0, t.y + t.h / 2.0, (t.h * 0.3).min(16.0), name);
            let label = if armed { "Tap again to start" } else { name };
            text_mid(cx, label, t.x + 40.0, t.y + t.h / 2.0, 13.0, t.w - 46.0, Weight::Bold, if armed { C_WHITE } else { cx.fg() });
            if allow && id != 0 {
                self.hits.add(t, Tap::Local("game", id as usize));
            }
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let Some(Tap::Local("game", id)) = self.hits.at(pos.x, pos.y).cloned() else {
            return None;
        };
        let id = id as u64;
        let confirm = cx.view.opt_bool("confirm", true);
        if confirm && !self.armed.is_some_and(|(a, at)| a == id && cx.view.time - at < 4.0) {
            self.armed = Some((id, cx.view.time));
            return None;
        }
        self.armed = None;
        Some(Action::with_args("steam.launch", json!({ "appid": id })))
    }
}
