//! `sessions`: local Claude Code / Codex sessions (working, waiting, idle) from feed `ai-sessions`.

use serde_json::Value;

use super::common::{feed_or_message, fmt_ago, message, unix_ms, GOOD, WARN};
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, color, ring, rounded_rect};
use crate::ui::text::{Align, Weight};
use macroquad::prelude::Vec2;

use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("sessions", || Box::new(Sessions));
}

fn agent_name(a: &str) -> &str {
    match a {
        "claude" => "Claude Code",
        "codex" => "Codex",
        o => o,
    }
}

/// `(working, waiting, idle)` counts of a session list.
pub fn counts(list: &[Value]) -> (usize, usize, usize) {
    let n = |s: &str| list.iter().filter(|x| x["state"] == s).count();
    (n("working"), n("waiting"), n("idle"))
}

struct Sessions;

/// How many rows of tiles are shown and how high they are: a little lower when that makes room for
/// all of them.
fn tile_rows(height: f32, gap: f32, needed: usize) -> (usize, f32) {
    let (full, least) = (56.0, 47.0);
    let fit = |h: f32| ((height + gap) / (h + gap)).floor().max(1.0) as usize;
    if needed <= fit(full) || needed > fit(least) {
        return (fit(full), full);
    }
    (needed, (height + gap) / needed as f32 - gap)
}

/// Sessions of the feed that wait for an Allow/Deny from the phone.
fn pending(data: &Value) -> usize {
    data["sessions"].as_array().map_or(0, |l| l.iter().map(|s| s["pending"].as_u64().unwrap_or(0) as usize).sum())
}

impl WidgetImpl for Sessions {
    /// A tap shows the permission prompts that are waiting (the prompt card also appears by itself).
    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, _pos: Vec2) -> Option<Action> {
        cx.show_prompts();
        None
    }

    fn hidden(&mut self, w: &WidgetView) -> bool {
        feed_or_message(w).is_ok_and(|d| d["sessions"].as_array().is_none_or(Vec::is_empty))
    }

    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let data = match feed_or_message(w) {
            Ok(d) => d,
            Err(m) => return message(cx, r, &m),
        };
        let list = data["sessions"].as_array().map(|a| a.as_slice()).unwrap_or_default();
        if list.is_empty() {
            return message(cx, r, "No AI sessions running");
        }
        let (work, wait, idle) = counts(list);
        let body = Rect::new(r.x, r.y + 20.0, r.w, r.h - 20.0);
        let now = unix_ms();
        let grid = w.opt_str("layout").unwrap_or("grid") != "list";
        let shown = if grid {
            let min_w = 150.0;
            let cols = ((body.w / min_w) as usize).clamp(1, 4);
            let gap = 6.0;
            let cw = (body.w - gap * (cols as f32 - 1.0)) / cols as f32;
            let (rows, ch) = tile_rows(body.h, gap, list.len().div_ceil(cols));
            for (i, s) in list.iter().take(cols * rows).enumerate() {
                let (c, rw) = (i % cols, i / cols);
                let cr = Rect::new(body.x + c as f32 * (cw + gap), body.y + rw as f32 * (ch + gap), cw, ch);
                draw_tile(cx, cr, s, now);
            }
            (cols * rows).min(list.len())
        } else {
            let rh = 30.0;
            for (i, s) in list.iter().enumerate() {
                let y = body.y + i as f32 * rh;
                if y + rh > body.bottom() + 1.0 {
                    break;
                }
                draw_row(cx, Rect::new(body.x, y, body.w, rh), s, now);
            }
            ((body.h / rh) as usize).min(list.len())
        };
        let mut head = format!("{work} working · {wait} waiting · {idle} idle");
        let ask = pending(data);
        if ask > 0 {
            head.push_str(&format!(" · {ask} ask{} you", if ask == 1 { "s" } else { "" }));
        }
        if shown < list.len() {
            head.push_str(&format!(" · +{} more", list.len() - shown));
        }
        cx.fonts.draw_aligned(&head, r.x, r.y + 12.0, r.w, 12.0, Align::Left, Weight::Bold, cx.muted());
    }
}

fn state_color(cx: &DrawCtx, state: &str) -> macroquad::prelude::Color {
    match state {
        "working" => color(GOOD),
        "waiting" => color(WARN),
        _ => cx.muted(),
    }
}

fn draw_tile(cx: &DrawCtx, r: Rect, s: &Value, now: i64) {
    rounded_rect(r, cx.radius * 0.5, color(crate::core::model::mix(cx.pal.card(), cx.pal.fg, 0.06)));
    let p = r.inset(8.0);
    let st = s["state"].as_str().unwrap_or("idle");
    let col = state_color(cx, st);
    circle(p.x + 5.0, p.y + 8.0, 4.5, col);
    if s["pending"].as_u64().unwrap_or(0) > 0 {
        ring(p.x + 5.0, p.y + 8.0, 8.0, 1.5, col);
    }
    cx.fonts.draw_aligned(s["title"].as_str().unwrap_or("?"), p.x + 16.0, p.y + 13.0, p.w - 16.0, 14.0, Align::Left, Weight::Bold, cx.fg());
    let age = fmt_ago(now, s["updated"].as_i64().unwrap_or(now));
    let mut sub = format!("{} · {st} · {age}", agent_name(s["agent"].as_str().unwrap_or("")));
    if let Some(b) = s["branch"].as_str() {
        sub = format!("{sub} · {b}");
    }
    cx.fonts.draw_aligned(&sub, p.x, p.bottom() - 2.0, p.w, 11.0, Align::Left, Weight::Regular, cx.muted());
}

fn draw_row(cx: &DrawCtx, r: Rect, s: &Value, now: i64) {
    let st = s["state"].as_str().unwrap_or("idle");
    circle(r.x + 6.0, r.y + r.h / 2.0, 4.5, state_color(cx, st));
    let age = fmt_ago(now, s["updated"].as_i64().unwrap_or(now));
    let right = format!("{} · {age}", agent_name(s["agent"].as_str().unwrap_or("")));
    let rw = cx.fonts.width(&right, 11.0, Weight::Regular).min(r.w * 0.45);
    cx.fonts.draw_aligned(&right, r.right() - rw, r.y + r.h / 2.0 + 4.0, rw, 11.0, Align::Right, Weight::Regular, cx.muted());
    let mut title = s["title"].as_str().unwrap_or("?").to_string();
    if let Some(b) = s["branch"].as_str() {
        title = format!("{title}  ({b})");
    }
    cx.fonts.draw_aligned(&title, r.x + 18.0, r.y + r.h / 2.0 + 5.0, r.w - 18.0 - rw - 8.0, 14.0, Align::Left, Weight::Regular, cx.fg());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tiles_shrink_a_little_rather_than_hide_one() {
        assert_eq!(tile_rows(177.0, 6.0, 2), (2, 56.0));
        assert_eq!(tile_rows(177.0, 6.0, 3), (3, 55.0));
        assert_eq!(tile_rows(177.0, 6.0, 4), (2, 56.0), "four would be too low");
        assert_eq!(tile_rows(30.0, 6.0, 1), (1, 56.0));
    }

    #[test]
    fn counts_by_state() {
        let l = vec![json!({"state": "working"}), json!({"state": "idle"}), json!({"state": "idle"}), json!({"state": "waiting"})];
        assert_eq!(counts(&l), (1, 1, 2));
    }
}
