//! List widgets: `mail`, `inbox`, `slack`, `trello`.

use macroquad::prelude::Vec2;
use serde_json::{json, Value};

use super::util::*;
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, color, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, Bell, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("mail", || Box::new(Mail));
    reg.register("inbox", || Box::new(Inbox));
    reg.register("slack", || Box::new(Slack));
    reg.register("trello", || Box::new(Trello::default()));
}

/// "+N more" footer; returns nothing.
fn more(cx: &DrawCtx, r: Rect, y: f32, n: usize) {
    if n > 0 {
        cx.fonts.draw_aligned(&format!("+{n} more"), r.x, y, r.w, 11.0, Align::Right, Weight::Regular, cx.muted());
    }
}

// ---------------------------------------------------------------- mail

struct Mail;

impl WidgetImpl for Mail {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let d = match feed(w, "Add your IMAP accounts in the widget options") {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let accounts = d["accounts"].as_array().cloned().unwrap_or_default();
        let total: u64 = accounts.iter().filter_map(|a| a["unseen"].as_u64()).sum();
        let mut y = r.y + title_row(cx, r, "MAIL", &format!("{total} unread"));
        let show_folders = w.opt_bool("folders", true);
        let mut shown = 0;
        for a in &accounts {
            let nfold = if show_folders { a["folders"].as_array().map_or(0, Vec::len).min(4) } else { 0 };
            let need = 24.0 + nfold as f32 * 16.0;
            if y + need > r.bottom() + 1.0 && shown > 0 {
                break;
            }
            shown += 1;
            let name = str_of(a, "name");
            let unseen = a["unseen"].as_u64().unwrap_or(0);
            if let Some(e) = a["error"].as_str() {
                cx.fonts.draw_aligned(name, r.x, y + 15.0, r.w * 0.4, 14.0, Align::Left, Weight::Bold, cx.fg());
                cx.fonts.draw_aligned(e, r.x + r.w * 0.4, y + 14.0, r.w * 0.6, 11.0, Align::Right, Weight::Regular, bad());
                y += 24.0;
                continue;
            }
            cx.fonts.draw_aligned(name, r.x, y + 15.0, r.w - 50.0, 14.0, Align::Left, Weight::Bold, cx.fg());
            let col = if unseen > 0 { cx.accent() } else { cx.track() };
            let txt = unseen.to_string();
            let bw = cx.fonts.width(&txt, 12.0, Weight::Bold) + 14.0;
            rounded_rect(Rect::new(r.right() - bw, y + 2.0, bw, 18.0), 9.0, col);
            cx.fonts.draw_aligned(&txt, r.right() - bw, y + 15.0, bw, 12.0, Align::Center, Weight::Bold, if unseen > 0 { color([255, 255, 255]) } else { cx.muted() });
            y += 24.0;
            if show_folders {
                for f in a["folders"].as_array().into_iter().flatten().take(4) {
                    let label = str_of(f, "name");
                    let right = match f["unseen"].as_u64() {
                        Some(n) => n.to_string(),
                        None => "?".into(),
                    };
                    cx.fonts.draw_aligned(label, r.x + 10.0, y + 11.0, r.w - 50.0, 11.0, Align::Left, Weight::Regular, cx.muted());
                    cx.fonts.draw_aligned(&right, r.x, y + 11.0, r.w, 11.0, Align::Right, Weight::Regular, cx.muted());
                    y += 16.0;
                }
            }
        }
        more(cx, r, r.bottom(), accounts.len().saturating_sub(shown));
    }
}

// ---------------------------------------------------------------- inbox

struct Inbox;

impl WidgetImpl for Inbox {
    fn hidden(&mut self, w: &WidgetView) -> bool {
        matches!(feed(w, ""), Feed::Data(d) if d["items"].as_array().is_none_or(Vec::is_empty))
    }

    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let d = match feed(w, "") {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let items = d["items"].as_array().cloned().unwrap_or_default();
        let now = w.first_feed().map_or(0, |f| f.t);
        let mut y = r.y + title_row(cx, r, "NOTIFICATIONS", if items.is_empty() { "" } else { "hold to clear" });
        if items.is_empty() {
            let body = Rect::new(r.x, y, r.w, r.bottom() - y);
            return crate::ui::empty::draw(cx, body, "Nothing yet. Send one with POST /api/notify");
        }
        let mut shown = 0;
        for it in &items {
            let h = 36.0;
            if y + h > r.bottom() + 1.0 && shown > 0 {
                break;
            }
            shown += 1;
            let dot = match str_of(it, "level") {
                "error" => bad(),
                "warn" => warn(),
                _ => cx.accent(),
            };
            circle(r.x + 5.0, y + 9.0, 4.0, dot);
            let when = it["t"].as_i64().map(|t| age((now - t) / 1000)).unwrap_or_default();
            let title = if str_of(it, "title").is_empty() { str_of(it, "text") } else { str_of(it, "title") };
            cx.fonts.draw_aligned(title, r.x + 16.0, y + 13.0, r.w - 56.0, 13.0, Align::Left, Weight::Bold, cx.fg());
            cx.fonts.draw_aligned(&when, r.right() - 36.0, y + 13.0, 36.0, 11.0, Align::Right, Weight::Regular, cx.muted());
            if !str_of(it, "title").is_empty() {
                cx.fonts.draw_aligned(str_of(it, "text"), r.x + 16.0, y + 28.0, r.w - 16.0, 11.0, Align::Left, Weight::Regular, cx.muted());
            }
            y += h;
        }
        more(cx, r, r.bottom(), items.len().saturating_sub(shown));
    }

    fn on_long_press(&mut self, _cx: &mut TapCtx, _rect: Rect, _pos: Vec2) -> Option<Action> {
        Some(Action::new("inbox.clear"))
    }
}

// ---------------------------------------------------------------- slack

struct Slack;

impl WidgetImpl for Slack {
    /// The newest message, for those who asked for it.
    fn bell(&mut self, w: &WidgetView) -> Option<Bell> {
        let newest = w.first_feed_data().filter(|_| w.opt_bool("toast", false))?["items"].get(0)?.clone();
        let text = format!("{}: {}", str_of(&newest, "who"), str_of(&newest, "text"));
        let since = (newest["ts"].as_f64()? * 1000.0) as i64;
        Some(Bell { since, text, insist: false, sound: None, vibrate: false })
    }

    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let d = match feed(w, "Store a Slack user token as a secret first") {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let note = format!("{} mentions · {} DMs", d["mentions"].as_u64().unwrap_or(0), d["dms"].as_u64().unwrap_or(0));
        let mut y = r.y + title_row(cx, r, &format!("SLACK {}", str_of(d, "team")).trim_end().to_uppercase(), &note);
        let items = d["items"].as_array().cloned().unwrap_or_default();
        if items.is_empty() {
            cx.fonts.draw_aligned("All caught up", r.x, y + 26.0, r.w, 14.0, Align::Center, Weight::Regular, cx.muted());
            return;
        }
        let show_text = w.opt_bool("text", false);
        let now = w.first_feed().map_or(0, |f| f.t / 1000);
        let h = if show_text { 40.0 } else { 24.0 };
        let mut shown = 0;
        for it in &items {
            if y + h > r.bottom() + 1.0 && shown > 0 {
                break;
            }
            shown += 1;
            let dm = str_of(it, "kind") == "dm";
            circle(r.x + 5.0, y + 9.0, 4.0, if dm { cx.accent() } else { warn() });
            let who = str_of(it, "who");
            let place = str_of(it, "where");
            let when = it["ts"].as_f64().map(|t| age(now - t as i64)).unwrap_or_default();
            let head = if place.is_empty() { who.to_string() } else { format!("{who} · {place}") };
            cx.fonts.draw_aligned(&head, r.x + 16.0, y + 13.0, r.w - 52.0, 13.0, Align::Left, Weight::Bold, cx.fg());
            cx.fonts.draw_aligned(&when, r.right() - 34.0, y + 13.0, 34.0, 11.0, Align::Right, Weight::Regular, cx.muted());
            if show_text {
                cx.fonts.draw_aligned(str_of(it, "text"), r.x + 16.0, y + 29.0, r.w - 16.0, 11.0, Align::Left, Weight::Regular, cx.muted());
            }
            y += h;
        }
        more(cx, r, r.bottom(), items.len().saturating_sub(shown));
    }
}

// ---------------------------------------------------------------- trello

#[derive(Default)]
struct Trello {
    hits: Hits<String>,
}

/// Where a card falls relative to today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bucket {
    Overdue,
    Today,
    Next,
    NoDue,
    Done,
}

pub fn bucket(card: &Value, today: i64) -> Bucket {
    if card["done"].as_bool() == Some(true) {
        return Bucket::Done;
    }
    match card["due"].as_str().and_then(iso_day) {
        None => Bucket::NoDue,
        Some(d) if d < today => Bucket::Overdue,
        Some(d) if d == today => Bucket::Today,
        Some(_) => Bucket::Next,
    }
}

impl WidgetImpl for Trello {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let d = match feed(w, "Store a Trello key and token as secrets first") {
            Feed::Data(d) => d,
            Feed::Message(m, e) => return message(cx, rect, &m, e),
        };
        let r = cx.inner(rect);
        let boards = w.opt_str("boards").unwrap_or("");
        let (show_done, no_due, open) = (w.opt_bool("showDone", false), w.opt_bool("noDue", true), w.opt_bool("open", false));
        let td = today(w.now);
        let cards: Vec<(Bucket, &Value)> = d["cards"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| in_filter(boards, str_of(c, "board")))
            .map(|c| (bucket(c, td), c))
            .filter(|(b, _)| (show_done || *b != Bucket::Done) && (no_due || *b != Bucket::NoDue))
            .collect();
        let overdue = cards.iter().filter(|(b, _)| *b == Bucket::Overdue).count();
        let mut y = r.y + title_row(cx, r, "TASKS", &if overdue > 0 { format!("{overdue} overdue") } else { format!("{} cards", cards.len()) });
        if cards.is_empty() {
            cx.fonts.draw_aligned("No cards", r.x, y + 26.0, r.w, 14.0, Align::Center, Weight::Regular, cx.muted());
            return;
        }
        let mut shown = 0;
        for (b, c) in &cards {
            let h = 34.0;
            if y + h > r.bottom() + 1.0 && shown > 0 {
                break;
            }
            shown += 1;
            let col = match b {
                Bucket::Overdue => bad(),
                Bucket::Today => warn(),
                Bucket::Next => cx.accent(),
                Bucket::NoDue | Bucket::Done => cx.muted(),
            };
            rounded_rect(Rect::new(r.x, y + 2.0, 3.0, h - 8.0), 1.5, col);
            let due = c["due"].as_str().and_then(|s| s.get(5..10)).unwrap_or("");
            cx.fonts.draw_aligned(str_of(c, "name"), r.x + 10.0, y + 13.0, r.w - 58.0, 13.0, Align::Left, Weight::Bold, cx.fg());
            cx.fonts.draw_aligned(due, r.right() - 46.0, y + 13.0, 46.0, 11.0, Align::Right, Weight::Regular, col);
            let sub = format!("{} · {}", str_of(c, "board"), str_of(c, "list"));
            cx.fonts.draw_aligned(&sub, r.x + 10.0, y + 27.0, r.w - 10.0, 11.0, Align::Left, Weight::Regular, cx.muted());
            if open {
                self.hits.add(Rect::new(r.x, y, r.w, h), str_of(c, "id").to_string());
            }
            y += h;
        }
        more(cx, r, r.bottom(), cards.len().saturating_sub(shown));
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let id = self.hits.at(pos.x, pos.y)?;
        Some(Action::with_args("trello.open", json!({ "id": id })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::ClockTime;

    #[test]
    fn cards_fall_into_buckets() {
        let now = ClockTime { year: 2026, month: 12, day: 18, weekday: 4, hour: 9, minute: 0, second: 0 };
        let td = today(now);
        let c = |due: Value, done: bool| json!({ "due": due, "done": done });
        assert_eq!(bucket(&c(json!("2026-12-17T08:00:00.000Z"), false), td), Bucket::Overdue);
        assert_eq!(bucket(&c(json!("2026-12-18T23:00:00.000Z"), false), td), Bucket::Today);
        assert_eq!(bucket(&c(json!("2026-12-30T00:00:00.000Z"), false), td), Bucket::Next);
        assert_eq!(bucket(&c(Value::Null, false), td), Bucket::NoDue);
        assert_eq!(bucket(&c(json!("2026-12-17T08:00:00.000Z"), true), td), Bucket::Done);
    }
}
