//! Widget group "deck-control" (Control Deck): app-dock, hotkeys, macro-pad, snippets,
//! script-pad, task-runner, dev-servers, project-launcher, display-profiles, window-layouts,
//! midi-pad, osc-pad, workflow-runner, services, desktops, power-plans, system-keys,
//! power-controls.
//!
//! The phone only shows the lines of the widget's own options and sends the index of the tapped
//! entry; the agent runs what the *current config* says (`crates/agent/src/providers/deck_control.rs`).
//! Destructive controls (power, service stop/restart, dev-server stop, workflow start) need a second
//! tap within 4 s: the first tap sends the action unconfirmed (the agent arms), the second adds
//! `confirm: true`.

#[path = "deck_control/cells.rs"]
mod cells;
#[path = "deck_control/model.rs"]
pub mod model;

use macroquad::prelude::*;

use super::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, rounded_rect};
use crate::ui::text::{Align, Weight};
use cells::{Cell, Tone};
use model::Armed;

pub const KINDS: [&str; 18] = [
    "app-dock",
    "hotkeys",
    "macro-pad",
    "snippets",
    "script-pad",
    "task-runner",
    "dev-servers",
    "project-launcher",
    "display-profiles",
    "window-layouts",
    "midi-pad",
    "osc-pad",
    "workflow-runner",
    "services",
    "desktops",
    "power-plans",
    "system-keys",
    "power-controls",
];

pub fn register(reg: &mut WidgetRegistry) {
    for k in KINDS {
        reg.register(k, || Box::new(Deck::default()));
    }
}

#[derive(Default)]
struct Deck {
    armed: Armed,
}

fn inner(rect: Rect) -> Rect {
    let pad = (rect.h.min(rect.w) * 0.08).clamp(4.0, 12.0);
    Rect::new(rect.x + pad, rect.y + pad, rect.w - 2.0 * pad, rect.h - 2.0 * pad)
}

fn tone_color(cx: &DrawCtx, t: Tone) -> Option<Color> {
    match t {
        Tone::Idle => None,
        Tone::Running => Some(cx.accent()),
        Tone::Ok => Some(Color::new(0.20, 0.78, 0.45, 1.0)),
        Tone::Fail => Some(Color::new(0.93, 0.31, 0.31, 1.0)),
        Tone::Active => Some(cx.accent()),
    }
}

fn draw_cell(cx: &DrawCtx, c: &Cell, armed: bool, time: f64) {
    let r = c.rect;
    let radius = (r.h * 0.18).min(14.0);
    let base = cx.track();
    let tone = if armed { Tone::Fail } else { c.tone };
    let custom = c.colour.filter(|_| !armed).map(crate::ui::shapes::color);
    match custom.or_else(|| tone_color(cx, tone)) {
        Some(col) => {
            let a = if tone == Tone::Running { 0.18 + 0.12 * ((time * 4.0).sin() as f32 * 0.5 + 0.5) } else { 0.22 };
            // one blended fill (two stacked translucent fills leave dark corners)
            let mix = |b: f32, t: f32| b * (1.0 - a) + t * a;
            rounded_rect(r, radius, Color::new(mix(base.r, col.r), mix(base.g, col.g), mix(base.b, col.b), 1.0));
            circle(r.x + 8.0, r.y + 8.0, 3.5, col);
        }
        None => rounded_rect(r, radius, base),
    }
    let label = if armed { "Tap again" } else { c.label.as_str() };
    let wide = r.w > r.h * 2.0;
    let size = if r.w > r.h * 2.0 { (r.h * 0.3).clamp(12.0, 17.0) } else { (r.h * 0.22).clamp(10.0, 17.0) };
    if c.small {
        cx.fonts.draw_icon(&c.icon, r.x + r.w / 2.0, r.y + r.h / 2.0, (r.h * 0.4).clamp(12.0, 24.0), cx.fg());
    } else if wide {
        let isz = (r.h * 0.46).clamp(14.0, 30.0);
        cx.fonts.draw_icon(&c.icon, r.x + r.h * 0.5, r.y + r.h / 2.0, isz, cx.fg());
        let tx = r.x + r.h;
        let tw = r.w - r.h - 8.0;
        let two = !c.sub.is_empty() && r.h >= 36.0;
        let mid = if two { r.y + r.h * 0.36 } else { r.y + r.h / 2.0 };
        cx.fonts.draw_aligned(label, tx, mid + size * 0.35, tw, size, Align::Left, Weight::Bold, cx.fg());
        if two {
            cx.fonts.draw_aligned(&c.sub, tx, r.y + r.h * 0.72 + size * 0.3, tw, size * 0.8, Align::Left, Weight::Regular, cx.muted());
        }
    } else {
        let has_icon = !c.icon.is_empty();
        if has_icon {
            let isz = (r.h * 0.36).clamp(14.0, 34.0);
            let cy = if label.is_empty() { r.y + r.h / 2.0 } else { r.y + r.h * 0.36 };
            cx.fonts.draw_icon(&c.icon, r.x + r.w / 2.0, cy, isz, cx.fg());
        }
        let mid = if has_icon { r.y + r.h * 0.72 } else { r.y + r.h * 0.45 };
        cx.fonts.draw_aligned(label, r.x + 4.0, mid + size * 0.35, r.w - 8.0, size, Align::Center, Weight::Bold, cx.fg());
        if !c.sub.is_empty() && r.h >= 56.0 {
            cx.fonts.draw_aligned(&c.sub, r.x + 4.0, mid + size * 1.25, r.w - 8.0, size * 0.78, Align::Center, Weight::Regular, cx.muted());
        }
    }
}

impl WidgetImpl for Deck {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let mut r = inner(rect);
        let title = w.opt_str("title").unwrap_or("");
        if !title.is_empty() && r.h > 90.0 {
            cx.fonts.draw_aligned(title, r.x, r.y + 14.0, r.w, 15.0, Align::Left, Weight::Bold, cx.muted());
            r = Rect::new(r.x, r.y + 24.0, r.w, r.h - 24.0);
        }
        match cells::build(w, r) {
            Err(msg) => {
                let lines = cx.fonts.wrap(&msg, 14.0, r.w, Weight::Regular);
                let top = r.y + r.h / 2.0 - lines.len() as f32 * 10.0;
                for (i, l) in lines.iter().enumerate() {
                    cx.fonts.draw_aligned(l, r.x, top + i as f32 * 20.0 + 5.0, r.w, 14.0, Align::Center, Weight::Regular, cx.muted());
                }
            }
            Ok(list) => {
                for c in &list {
                    let armed = c.act.as_ref().and_then(|a| a.confirm_key.as_deref()).is_some_and(|k| self.armed.is_armed(k, w.time));
                    draw_cell(cx, c, armed, w.time);
                }
            }
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        let mut r = inner(rect);
        let title = cx.view.opt_str("title").unwrap_or("");
        if !title.is_empty() && r.h > 90.0 {
            r = Rect::new(r.x, r.y + 24.0, r.w, r.h - 24.0);
        }
        let list = cells::build(cx.view, r).ok()?;
        let cell = list.iter().find(|c| c.act.is_some() && c.rect.contains(pos.x, pos.y))?;
        let act = cell.act.as_ref()?;
        let mut args = act.args.clone();
        if let Some(key) = &act.confirm_key {
            let second = self.armed.tap(key, cx.view.time);
            if second {
                args["confirm"] = serde_json::json!(true);
            } else {
                cx.toast("Tap again to confirm");
            }
        }
        Some(Action::with_args(act.name, args))
    }
}

#[cfg(test)]
#[path = "deck_control/tests.rs"]
mod tests;
