//! Things that interrupt the panel: permission prompts from coding-agent tools (Allow / Deny /
//! Always allow this session), notification toasts, and the full-page text panel of `html`
//! widgets and plugins. All three are fed by the always-on `attention` feed (`docs/HOOKS.md`).

use std::collections::HashSet;

use crate::ui::screen::mouse_position;
use macroquad::prelude::{
    draw_rectangle, is_key_pressed, is_mouse_button_down, is_mouse_button_pressed,
    is_mouse_button_released, Color, KeyCode, MouseButton,
};
use rustbox_protocol::FeedEvent;
use serde_json::Value;

use crate::core::layout::Rect;
use crate::core::model::{mix, Palette};
use crate::core::phrases::tr;
use crate::ui::shapes::{color, rounded_rect, with_alpha};
use crate::ui::style;
use crate::ui::text::{Align, Fonts, Weight};
use crate::widgets::web_public::html_lines;

/// Feed id (`protocol::GLOBAL_FEEDS`).
pub const FEED: &str = "attention";
const MAX_PANEL_LINES: usize = 2000;

#[derive(Debug, Clone, PartialEq)]
pub struct Prompt {
    pub id: u64,
    pub agent: String,
    pub title: String,
    pub tool: String,
    pub detail: String,
    pub expires: i64,
}

/// An answer to send (`POST /api/prompt/<id>`).
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub id: u64,
    pub decision: &'static str,
}

struct Panel {
    title: String,
    lines: Vec<(String, u8)>,
    scroll: f32,
    last_y: Option<f32>,
    moved: f32,
}

#[derive(Default)]
pub struct Attn {
    primed: bool,
    seen: HashSet<u64>,
    prompts: Vec<Prompt>,
    answered: HashSet<u64>,
    snoozed: HashSet<u64>,
    /// The user asked to see snoozed prompts again (tap on the sessions widget).
    show_snoozed: bool,
    panel: Option<Panel>,
    now_ms: i64,
}

pub fn agent_name(a: &str) -> &str {
    match a {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "opencode" => "OpenCode",
        "cursor" => "Cursor",
        "copilot" => "Copilot CLI",
        "workbuddy" => "WorkBuddy",
        "hermes" => "Hermes",
        "pi" => "Pi",
        "vibe" => "Vibe",
        o => o,
    }
}

impl Attn {
    /// Take the latest `attention` event; returns toasts for notices not seen before.
    pub fn update(&mut self, ev: Option<&FeedEvent>) -> Vec<String> {
        let Some(ev) = ev.filter(|e| e.ok) else {
            return Vec::new();
        };
        self.now_ms = ev.t;
        let mut toasts = Vec::new();
        let first = !self.primed;
        self.primed = true;
        for n in ev.data["notices"].as_array().into_iter().flatten() {
            let Some(id) = n["id"].as_u64() else { continue };
            if self.seen.insert(id) && !first {
                let (t, x) = (
                    n["title"].as_str().unwrap_or(""),
                    n["text"].as_str().unwrap_or(""),
                );
                toasts.push(if x.is_empty() {
                    t.to_string()
                } else {
                    format!("{t}: {x}")
                });
            }
        }
        self.prompts = ev.data["prompts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| {
                Some(Prompt {
                    id: p["id"].as_u64()?,
                    agent: p["agent"].as_str().unwrap_or("").into(),
                    title: p["title"].as_str().unwrap_or("").into(),
                    tool: p["tool"].as_str().unwrap_or("").into(),
                    detail: p["detail"].as_str().unwrap_or("").into(),
                    expires: p["expires"].as_i64().unwrap_or(0),
                })
            })
            .collect();
        let live: HashSet<u64> = self.prompts.iter().map(|p| p.id).collect();
        self.answered.retain(|i| live.contains(i));
        self.snoozed.retain(|i| live.contains(i));
        self.prompts.retain(|p| !self.answered.contains(&p.id));
        if self.prompts.is_empty() {
            self.show_snoozed = false;
        }
        toasts
    }

    fn visible(&self) -> Option<&Prompt> {
        self.prompts
            .iter()
            .find(|p| self.show_snoozed || !self.snoozed.contains(&p.id))
    }

    /// Prompts waiting for an answer.
    pub fn pending(&self) -> usize {
        self.prompts.len()
    }

    /// Show snoozed prompts again (the sessions widget was tapped).
    pub fn show_prompts(&mut self) {
        self.show_snoozed = true;
    }

    pub fn open_panel(&mut self, title: &str, html: &str) {
        let mut lines: Vec<(String, u8)> = html_lines(html)
            .into_iter()
            .map(|l| (l.text, l.level))
            .collect();
        lines.truncate(MAX_PANEL_LINES);
        if lines.is_empty() {
            lines.push(("Nothing to show.".into(), 0));
        }
        self.panel = Some(Panel {
            title: title.chars().take(60).collect(),
            lines,
            scroll: 0.0,
            last_y: None,
            moved: 0.0,
        });
    }

    /// Does an overlay cover the panel (so widgets and swipes must not get the touches)?
    pub fn modal(&self) -> bool {
        self.panel.is_some() || self.visible().is_some()
    }

    /// Draw the overlay and handle its touches. Returns the answer to send, if any.
    pub fn frame(&mut self, fonts: &Fonts, pal: Palette, w: f32, h: f32) -> Option<Answer> {
        if self.panel.is_some() {
            self.panel_frame(fonts, pal, w, h);
            return None;
        }
        let p = self.visible()?.clone();
        let pressed = is_mouse_button_released(MouseButton::Left);
        let (mx, my) = mouse_position();
        draw_rectangle(0.0, 0.0, w, h, with_alpha([0, 0, 0], 0.62));
        let cw = (w * 0.9).min(620.0);
        let wide = cw >= 440.0;
        let detail = fonts.wrap(&p.detail, 13.0, cw - 32.0, Weight::Regular);
        let detail_n = detail.len().min(4);
        let btn_h = 44.0;
        let ch = (20.0
            + 24.0
            + 18.0
            + 22.0
            + detail_n as f32 * 17.0
            + 22.0
            + btn_h
            + if wide { 0.0 } else { btn_h + 8.0 }
            + 14.0)
            .min(h - 12.0);
        let card = Rect::new((w - cw) / 2.0, ((h - ch) / 2.0).max(6.0), cw, ch);
        style::gradient_rounded(
            card,
            16.0,
            mix(pal.bg, pal.tint, 0.28),
            mix(pal.bg, pal.tint, 0.14),
            0.98,
        );
        style::border(card, 16.0, 1.5, with_alpha(pal.accent, 0.8));
        let (x, mut y) = (card.x + 16.0, card.y + 26.0);
        fonts.draw_aligned(
            &tr(&if wide {
                format!("{} asks permission", agent_name(&p.agent))
            } else {
                format!("{} asks", agent_name(&p.agent))
            }),
            x,
            y,
            cw - 100.0,
            17.0,
            Align::Left,
            Weight::Bold,
            color(pal.fg),
        );
        let later = Rect::new(card.right() - 78.0, card.y + 8.0, 70.0, 28.0);
        fonts.draw_aligned(
            &tr("Later"),
            later.x,
            later.y + 19.0,
            later.w,
            13.0,
            Align::Right,
            Weight::Regular,
            color(pal.muted()),
        );
        y += 20.0;
        fonts.draw_aligned(
            &format!("{} · {}", p.title, p.tool),
            x,
            y,
            cw - 32.0,
            13.0,
            Align::Left,
            Weight::Bold,
            color(pal.accent),
        );
        y += 8.0;
        for l in detail.iter().take(detail_n) {
            y += 17.0;
            fonts.draw_aligned(
                l,
                x,
                y,
                cw - 32.0,
                13.0,
                Align::Left,
                Weight::Regular,
                color(pal.fg),
            );
        }
        if detail.len() > detail_n {
            y += 17.0;
            fonts.draw_aligned(
                "...",
                x,
                y,
                cw - 32.0,
                13.0,
                Align::Left,
                Weight::Regular,
                color(pal.muted()),
            );
        }
        y += 18.0;
        let left = ((p.expires - self.now_ms_live()) / 1000).max(0);
        let more = self.prompts.len().saturating_sub(1);
        let foot = if more > 0 {
            format!("Denies in {left}s without an answer · {more} more waiting")
        } else {
            format!("Denies in {left}s without an answer")
        };
        fonts.draw_aligned(
            &tr(&foot),
            x,
            y,
            cw - 32.0,
            11.0,
            Align::Left,
            Weight::Regular,
            color(pal.muted()),
        );
        y += 10.0;
        let bw = (cw - 32.0 - 16.0) / 3.0;
        let (deny, allow, always) = if wide {
            (
                Rect::new(x, y, bw, btn_h),
                Rect::new(x + bw + 8.0, y, bw, btn_h),
                Rect::new(x + 2.0 * (bw + 8.0), y, bw, btn_h),
            )
        } else {
            let hw = (cw - 32.0 - 8.0) / 2.0;
            (
                Rect::new(x, y, hw, btn_h),
                Rect::new(x + hw + 8.0, y, hw, btn_h),
                Rect::new(x, y + btn_h + 8.0, cw - 32.0, btn_h),
            )
        };
        let btn = |r: Rect, label: &str, fill: Option<Color>, fg: Color| {
            match fill {
                Some(c) => rounded_rect(r, 12.0, c),
                None => style::border(r, 12.0, 1.5, with_alpha(pal.accent, 0.9)),
            }
            fonts.draw_aligned(
                label,
                r.x,
                r.y + r.h / 2.0 + 5.0,
                r.w,
                15.0,
                Align::Center,
                Weight::Bold,
                fg,
            );
        };
        btn(
            deny,
            &tr("Deny"),
            Some(color([200, 70, 70])),
            color([255, 255, 255]),
        );
        btn(allow, &tr("Allow"), Some(color(pal.accent)), color(pal.bg));
        btn(always, &tr("Always this session"), None, color(pal.fg));
        if !pressed {
            return None;
        }
        let ans = |decision| Some(Answer { id: p.id, decision });
        if deny.contains(mx, my) {
            self.answered.insert(p.id);
            return ans("deny");
        }
        if allow.contains(mx, my) {
            self.answered.insert(p.id);
            return ans("allow");
        }
        if always.contains(mx, my) {
            self.answered.insert(p.id);
            return ans("always");
        }
        if later.contains(mx, my) || !card.contains(mx, my) {
            self.snoozed.insert(p.id);
            self.show_snoozed = false;
        }
        None
    }

    fn now_ms_live(&self) -> i64 {
        // the feed's own clock (the agent's), advanced by the frame time since it arrived is not
        // tracked; the 1 s feed keeps this within a second
        self.now_ms
    }

    fn panel_frame(&mut self, fonts: &Fonts, pal: Palette, w: f32, h: f32) {
        let Some(p) = self.panel.as_mut() else { return };
        draw_rectangle(0.0, 0.0, w, h, color(pal.bg));
        let m = 14.0;
        let head = 44.0;
        let body = Rect::new(m, head + 6.0, w - 2.0 * m, h - head - 12.0);
        // wrap
        let mut rows: Vec<(String, u8)> = Vec::new();
        for (t, lv) in &p.lines {
            let size = size_of(*lv);
            let wt = if *lv > 0 {
                Weight::Bold
            } else {
                Weight::Regular
            };
            for part in fonts.wrap(t, size, body.w, wt) {
                rows.push((part, *lv));
            }
        }
        let total: f32 = rows.iter().map(|(_, l)| size_of(*l) + 6.0).sum();
        let max_scroll = (total - body.h).max(0.0);
        // drag to scroll
        let (mx, my) = mouse_position();
        if is_mouse_button_pressed(MouseButton::Left) {
            p.last_y = Some(my);
            p.moved = 0.0;
        } else if is_mouse_button_down(MouseButton::Left) {
            if let Some(ly) = p.last_y {
                p.scroll = (p.scroll - (my - ly)).clamp(0.0, max_scroll);
                p.moved += (my - ly).abs();
                p.last_y = Some(my);
            }
        }
        let tapped = is_mouse_button_released(MouseButton::Left) && p.moved < 8.0;
        if is_mouse_button_released(MouseButton::Left) {
            p.last_y = None;
        }
        let mut y = body.y - p.scroll;
        for (t, lv) in &rows {
            let size = size_of(*lv);
            y += size;
            if y > body.y - size && y - size < body.bottom() {
                let (wt, col) = if *lv > 0 {
                    (Weight::Bold, color(pal.fg))
                } else {
                    (Weight::Regular, color(pal.fg))
                };
                if y - size >= body.y - 1.0 && y <= body.bottom() + size {
                    fonts.draw(t, body.x, y, size, wt, col);
                }
            }
            y += 6.0;
        }
        // header drawn over the scrolled text
        draw_rectangle(0.0, 0.0, w, head + 4.0, color(pal.bg));
        fonts.draw_aligned(
            &p.title,
            m,
            head / 2.0 + 6.0,
            w - 120.0,
            17.0,
            Align::Left,
            Weight::Bold,
            color(pal.fg),
        );
        let close = Rect::new(w - 90.0, 8.0, 80.0, 30.0);
        rounded_rect(close, 15.0, color(mix(pal.bg, pal.fg, 0.16)));
        fonts.draw_aligned(
            &tr("Close"),
            close.x,
            close.y + 20.0,
            close.w,
            14.0,
            Align::Center,
            Weight::Bold,
            color(pal.fg),
        );
        if max_scroll > 0.0 {
            let tr = Rect::new(w - 6.0, body.y, 3.0, body.h);
            rounded_rect(tr, 1.5, color(mix(pal.bg, pal.fg, 0.12)));
            let th = (body.h * body.h / total).max(24.0);
            let ty = body.y + (body.h - th) * (p.scroll / max_scroll);
            rounded_rect(Rect::new(tr.x, ty, 3.0, th), 1.5, color(pal.accent));
        }
        if (tapped && close.contains(mx, my)) || is_key_pressed(KeyCode::Escape) {
            self.panel = None;
        }
    }

    #[cfg(test)]
    pub fn panel_rows(&self) -> usize {
        self.panel.as_ref().map_or(0, |p| p.lines.len())
    }
}

fn size_of(level: u8) -> f32 {
    match level {
        1 => 24.0,
        2 => 19.0,
        3 => 16.0,
        _ => 14.0,
    }
}

/// Demo data for screenshots: one pending prompt.
pub fn demo_feed(now_ms: i64) -> FeedEvent {
    FeedEvent {
        id: FEED.into(),
        rev: 1,
        t: now_ms,
        ok: true,
        error: None,
        data: serde_json::json!({ "seq": 1, "notices": [], "prompts": [{
            "id": 1, "agent": "claude", "session": "demo", "title": "rustbox", "tool": "Bash",
            "detail": "cargo test --workspace && git push origin main --force-with-lease",
            "t": now_ms, "expires": now_ms + 87_000 }] }),
    }
}

#[allow(dead_code)]
fn _unused(_: &Value) {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ev(t: i64, data: Value) -> FeedEvent {
        FeedEvent {
            id: FEED.into(),
            rev: 1,
            t,
            ok: true,
            error: None,
            data,
        }
    }

    #[test]
    fn toasts_only_for_new_notices_after_the_first_event() {
        let mut a = Attn::default();
        let n = |id: u64, t: &str| json!({"id": id, "title": t, "text": "x", "level": "info"});
        assert!(a
            .update(Some(&ev(
                1,
                json!({"notices": [n(1, "old")], "prompts": []})
            )))
            .is_empty());
        let t = a.update(Some(&ev(
            2,
            json!({"notices": [n(1, "old"), n(2, "new")], "prompts": []}),
        )));
        assert_eq!(t, ["new: x"]);
        assert!(a
            .update(Some(&ev(
                3,
                json!({"notices": [n(2, "new")], "prompts": []})
            )))
            .is_empty());
    }

    #[test]
    fn prompts_snooze_and_answered_ones_disappear() {
        let mut a = Attn::default();
        let d = json!({"notices": [], "prompts": [{"id": 5, "agent": "claude", "title": "t", "tool": "Bash", "detail": "ls", "expires": 9}]});
        a.update(Some(&ev(1, d.clone())));
        assert!(a.modal() && a.pending() == 1);
        a.snoozed.insert(5);
        assert!(!a.modal());
        a.show_prompts();
        assert!(a.modal());
        a.answered.insert(5);
        a.update(Some(&ev(2, d)));
        assert_eq!(
            a.pending(),
            0,
            "an answered prompt stays hidden until the agent drops it"
        );
        a.update(Some(&ev(3, json!({"notices": [], "prompts": []}))));
        assert!(a.answered.is_empty() && !a.modal());
    }

    #[test]
    fn panel_takes_the_screen() {
        let mut a = Attn::default();
        a.open_panel("T", "<h1>Hi</h1><p>one</p><script>x()</script>");
        assert!(a.modal());
        assert_eq!(a.panel_rows(), 2);
        a.open_panel("T", "");
        assert_eq!(a.panel_rows(), 1);
    }
}
