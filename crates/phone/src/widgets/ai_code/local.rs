//! `llama-swap` (local LLM router) and `hermes-office` (Hermes gateway, agents, kanban boards).

use serde_json::Value;

use super::common::{feed_or_message, fmt_ago, fmt_count, message, unix_ms, GOOD, WARN};
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, color, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{DrawCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("llama-swap", || Box::new(LlamaSwap));
    reg.register("hermes-office", || Box::new(Hermes));
}

fn tile_bg(cx: &DrawCtx) -> macroquad::prelude::Color {
    color(crate::core::model::mix(cx.pal.card(), cx.pal.fg, 0.06))
}

struct LlamaSwap;

impl WidgetImpl for LlamaSwap {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        if w.feed_ids().is_empty() {
            return message(cx, r, "Set the llama-swap address in the widget options", cx.muted());
        }
        let d = match feed_or_message(w) {
            Ok(d) => d,
            Err(m) => return message(cx, r, &m, color(WARN)),
        };
        let connected = d["connected"].as_bool().unwrap_or(false);
        circle(r.x + 5.0, r.y + 9.0, 4.5, if connected { color(GOOD) } else { color(WARN) });
        cx.fonts.draw("llama-swap", r.x + 16.0, r.y + 14.0, 15.0, Weight::Bold, cx.fg());
        if let Some(v) = d["version"].as_str() {
            cx.fonts.draw_aligned(v, r.x, r.y + 13.0, r.w, 11.0, Align::Right, Weight::Regular, cx.muted());
        }
        if !connected {
            let msg = d["error"].as_str().unwrap_or("offline");
            return message(cx, Rect::new(r.x, r.y + 22.0, r.w, r.h - 22.0), msg, cx.muted());
        }
        let loaded: Vec<&str> = d["loaded"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let mut y = r.y + 30.0;
        cx.fonts.draw_aligned("Loaded models", r.x, y, r.w, 11.0, Align::Left, Weight::Bold, cx.muted());
        y += 6.0;
        if loaded.is_empty() {
            cx.fonts.draw_aligned("none loaded", r.x, y + 16.0, r.w, 13.0, Align::Left, Weight::Regular, cx.muted());
            y += 24.0;
        }
        let stats_h = 4.0 * 20.0 + 6.0;
        let fit = (((r.bottom() - stats_h - y) / 24.0).floor().max(0.0)) as usize;
        if !loaded.is_empty() && fit < loaded.len() {
            // no room for one row per model: a single line with all names
            cx.fonts.draw_aligned(&loaded.join(", "), r.x, y + 16.0, r.w, 12.0, Align::Left, Weight::Regular, cx.fg());
            y += 24.0;
        }
        for m in loaded.iter().take(if fit >= loaded.len() { loaded.len() } else { 0 }) {
            let pill = Rect::new(r.x, y, r.w, 20.0);
            rounded_rect(pill, 10.0, tile_bg(cx));
            circle(pill.x + 10.0, pill.y + 10.0, 3.5, color(GOOD));
            cx.fonts.draw_aligned(m, pill.x + 20.0, pill.y + 14.0, pill.w - 26.0, 12.0, Align::Left, Weight::Regular, cx.fg());
            y += 24.0;
        }
        let now = unix_ms();
        let num = |k: &str| d[k].as_f64().map(fmt_count);
        let rows = [
            ("Requests", num("today_requests")),
            ("Tokens in/out", d["today_input"].as_f64().zip(d["today_output"].as_f64()).map(|(i, o)| format!("{} / {}", fmt_count(i), fmt_count(o)))),
            ("Speed", d["gen_tps"].as_f64().map(|t| format!("{t:.1} tok/s"))),
            ("Last request", d["last_request"].as_i64().map(|t| format!("{} ago", fmt_ago(now, t)))),
        ];
        let mut sy = (r.bottom() - stats_h + 8.0).max(y + 4.0);
        for (label, val) in rows {
            if sy + 14.0 > r.bottom() + 2.0 {
                break;
            }
            cx.fonts.draw_aligned(label, r.x, sy + 12.0, r.w * 0.5, 12.0, Align::Left, Weight::Regular, cx.muted());
            cx.fonts.draw_aligned(val.as_deref().unwrap_or("-"), r.x, sy + 12.0, r.w, 13.0, Align::Right, Weight::Bold, cx.fg());
            sy += 20.0;
        }
    }
}

/// Boards that pass the `boards` filter (slug or name, case-insensitive; empty = all).
pub fn filter_boards<'a>(boards: &'a [Value], wanted: &[String]) -> Vec<&'a Value> {
    boards
        .iter()
        .filter(|b| {
            wanted.is_empty()
                || wanted.iter().any(|w| {
                    let w = w.trim();
                    b["slug"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(w)) || b["name"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(w))
                })
        })
        .collect()
}

struct Hermes;

fn status_color(cx: &DrawCtx, s: &str) -> macroquad::prelude::Color {
    match s {
        "busy" => color(GOOD),
        "idle" => cx.accent(),
        _ => cx.muted(),
    }
}

impl WidgetImpl for Hermes {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let d = match feed_or_message(w) {
            Ok(d) => d,
            Err(m) => return message(cx, r, &m, cx.muted()),
        };
        let online = d["online"].as_bool().unwrap_or(false);
        circle(r.x + 5.0, r.y + 9.0, 4.5, if online { color(GOOD) } else { color(WARN) });
        cx.fonts.draw("Hermes", r.x + 16.0, r.y + 14.0, 15.0, Weight::Bold, cx.fg());
        let status = match (online, r.w > 230.0) {
            (true, true) => "gateway online",
            (false, true) => "gateway offline",
            (true, false) => "online",
            (false, false) => "offline",
        };
        cx.fonts.draw_aligned(status, r.x, r.y + 13.0, r.w, 11.0, Align::Right, Weight::Regular, cx.muted());
        let body = Rect::new(r.x, r.y + 24.0, r.w, r.h - 24.0);
        let show = w.opt_str("show").unwrap_or("both");
        let agents = d["agents"].as_array().map(|a| a.as_slice()).unwrap_or_default();
        let wanted: Vec<String> = w
            .options()
            .get("boards")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let boards = filter_boards(d["boards"].as_array().map(|a| a.as_slice()).unwrap_or_default(), &wanted);
        let (want_agents, want_boards) = (show != "kanban", show != "agents");
        let side_by_side = want_agents && want_boards && body.w >= body.h * 1.3;
        let (a_rect, b_rect) = match (want_agents, want_boards) {
            (true, true) if side_by_side => (Rect::new(body.x, body.y, body.w * 0.6 - 4.0, body.h), Rect::new(body.x + body.w * 0.6 + 4.0, body.y, body.w * 0.4 - 4.0, body.h)),
            (true, true) => (Rect::new(body.x, body.y, body.w, body.h * 0.6), Rect::new(body.x, body.y + body.h * 0.6 + 4.0, body.w, body.h * 0.4 - 4.0)),
            _ => (body, body),
        };
        let now = unix_ms();
        if want_agents {
            let rows = w.opt_f64("rows", 0.0).max(0.0) as usize;
            let cards = matches!(w.opt_str("view"), Some("cards" | "office")) || (w.opt_str("view").unwrap_or("auto") == "auto" && a_rect.w > 360.0 && a_rect.h > 110.0);
            draw_agents(cx, a_rect, agents, rows, cards, now);
        }
        if want_boards {
            draw_boards(cx, b_rect, &boards);
        }
    }
}

fn draw_agents(cx: &DrawCtx, r: Rect, agents: &[Value], rows: usize, cards: bool, now: i64) {
    cx.fonts.draw_aligned("Agents", r.x, r.y + 11.0, r.w, 11.0, Align::Left, Weight::Bold, cx.muted());
    let body = Rect::new(r.x, r.y + 18.0, r.w, r.h - 18.0);
    if agents.is_empty() {
        return cx.fonts.draw_aligned("No Hermes profiles found", body.x, body.y + 18.0, body.w, 13.0, Align::Left, Weight::Regular, cx.muted());
    }
    if cards {
        let (cw, ch, gap) = (150.0_f32.min(body.w), 54.0, 6.0);
        let cols = (((body.w + gap) / (cw + gap)) as usize).max(1);
        let cw = (body.w - gap * (cols as f32 - 1.0)) / cols as f32;
        let max_rows = ((body.h + gap) / (ch + gap)).floor().max(1.0) as usize;
        for (i, a) in agents.iter().take(cols * max_rows).enumerate() {
            let cr = Rect::new(body.x + (i % cols) as f32 * (cw + gap), body.y + (i / cols) as f32 * (ch + gap), cw, ch);
            rounded_rect(cr, cx.radius * 0.5, tile_bg(cx));
            let st = a["status"].as_str().unwrap_or("idle");
            circle(cr.x + 12.0, cr.y + 15.0, 4.5, status_color(cx, st));
            cx.fonts.draw_aligned(a["name"].as_str().unwrap_or("?"), cr.x + 24.0, cr.y + 20.0, cr.w - 30.0, 14.0, Align::Left, Weight::Bold, cx.fg());
            let ago = a["last_active"].as_i64().map(|t| format!("{st} · {} ago", fmt_ago(now, t))).unwrap_or_else(|| st.to_string());
            cx.fonts.draw_aligned(&ago, cr.x + 10.0, cr.bottom() - 10.0, cr.w - 16.0, 11.0, Align::Left, Weight::Regular, cx.muted());
        }
    } else {
        let rh = 24.0;
        let cap = if rows > 0 { rows } else { (body.h / rh) as usize };
        for (i, a) in agents.iter().take(cap).enumerate() {
            let y = body.y + i as f32 * rh;
            if y + rh > body.bottom() + 1.0 {
                break;
            }
            let st = a["status"].as_str().unwrap_or("idle");
            circle(body.x + 6.0, y + rh / 2.0, 4.5, status_color(cx, st));
            let ago = a["last_active"].as_i64().map(|t| format!("{st} · {}", fmt_ago(now, t))).unwrap_or_else(|| st.to_string());
            let aw = cx.fonts.width(&ago, 11.0, Weight::Regular).min(body.w * 0.4);
            cx.fonts.draw_aligned(&ago, body.right() - aw, y + rh / 2.0 + 4.0, aw, 11.0, Align::Right, Weight::Regular, cx.muted());
            cx.fonts.draw_aligned(a["name"].as_str().unwrap_or("?"), body.x + 18.0, y + rh / 2.0 + 5.0, body.w - aw - 26.0, 14.0, Align::Left, Weight::Regular, cx.fg());
        }
    }
}

fn draw_boards(cx: &DrawCtx, r: Rect, boards: &[&Value]) {
    cx.fonts.draw_aligned("Kanban boards", r.x, r.y + 11.0, r.w, 11.0, Align::Left, Weight::Bold, cx.muted());
    let body = Rect::new(r.x, r.y + 18.0, r.w, r.h - 18.0);
    if boards.is_empty() {
        return cx.fonts.draw_aligned("No boards", body.x, body.y + 18.0, body.w, 13.0, Align::Left, Weight::Regular, cx.muted());
    }
    for (i, b) in boards.iter().enumerate() {
        let y = body.y + i as f32 * 24.0;
        if y + 24.0 > body.bottom() + 1.0 {
            break;
        }
        let icon = b["icon"].as_str().unwrap_or("");
        let name = if icon.is_empty() { b["name"].as_str().unwrap_or("?").to_string() } else { format!("{icon} {}", b["name"].as_str().unwrap_or("?")) };
        cx.fonts.draw_aligned(&name, body.x, y + 17.0, body.w, 14.0, Align::Left, Weight::Regular, cx.fg());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn board_filter_matches_slug_or_name_ignoring_case() {
        let boards = vec![json!({"slug": "main", "name": "Main board"}), json!({"slug": "ops", "name": "Operations"})];
        assert_eq!(filter_boards(&boards, &[]).len(), 2);
        assert_eq!(filter_boards(&boards, &["MAIN".to_string()]).len(), 1);
        assert_eq!(filter_boards(&boards, &["operations".to_string()])[0]["slug"], "ops");
        assert!(filter_boards(&boards, &["nope".to_string()]).is_empty());
    }
}
