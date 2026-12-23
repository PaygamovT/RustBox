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
use crate::ui::pace;
use crate::ui::shapes::rounded_rect;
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
    use crate::ui::icons;
    let r = c.rect;
    let radius = (r.h * 0.2).min(16.0);
    let base = cx.track();
    // picture: the entry's own icon, else one guessed from its text, else the kind's
    let icon = if c.icon.is_empty() {
        icons::guess(&c.label, &c.hint).filter(|_| c.letter).or_else(|| icons::from_glyph(&c.hint))
    } else {
        icons::from_glyph(&c.icon)
    };
    let hue = match icon {
        Some(name) => icons::tint(name),
        None if c.letter => Some(icons::hashed_tint(&c.label)),
        None => None,
    };
    let tone = if armed { Tone::Fail } else { c.tone };
    let custom = c.colour.filter(|_| !armed).map(crate::ui::shapes::color);
    let state = custom.or_else(|| tone_color(cx, tone));
    let fill = match (state, hue) {
        (Some(col), _) => {
            if tone == Tone::Running {
                pace::want(12.0);
            }
            let a = if tone == Tone::Running { 0.24 + 0.14 * ((time * 4.0).sin() as f32 * 0.5 + 0.5) } else { 0.3 };
            icons::tile_fill(base, col, a)
        }
        // row buttons stay quiet: only their picture is coloured
        (None, Some(col)) if !c.small => icons::tile_fill(base, col, 0.2),
        _ => base,
    };
    rounded_rect(r, radius, fill);
    let tint = state.or(hue).unwrap_or(cx.fg());
    let picture = |x: f32, y: f32, size: f32| match icon {
        Some(name) => {
            icons::draw(name, x, y, size, tint);
        }
        None if c.icon.is_empty() => icons::monogram(cx.fonts, &c.label, x, y, size, tint),
        None => cx.fonts.draw_icon(&c.icon, x, y, size, tint),
    };
    let has_icon = icon.is_some() || !c.icon.is_empty() || c.letter;
    let label = if armed { "Tap again" } else { c.label.as_str() };
    let wide = r.w > r.h * 2.0;
    let size = if wide { (r.h * 0.3).clamp(12.0, 17.0) } else { (r.h * 0.18).clamp(11.0, 17.0) };
    if c.small {
        picture(r.x + r.w / 2.0, r.y + r.h / 2.0, (r.h * 0.45).clamp(12.0, 24.0));
    } else if wide {
        let side = if has_icon { r.h.min(64.0) } else { 10.0 };
        if has_icon {
            picture(r.x + side * 0.5, r.y + r.h / 2.0, (side * 0.5).clamp(14.0, 30.0));
        }
        let tx = r.x + side;
        let tw = r.w - side - 8.0;
        let two = !c.sub.is_empty() && r.h >= 36.0;
        let mid = if two { r.y + r.h * 0.36 } else { r.y + r.h / 2.0 };
        cx.fonts.draw_aligned(label, tx, mid + size * 0.35, tw, size, Align::Left, Weight::Bold, cx.fg());
        if two {
            cx.fonts.draw_aligned(&c.sub, tx, r.y + r.h * 0.72 + size * 0.3, tw, size * 0.8, Align::Left, Weight::Regular, cx.muted());
        }
    } else {
        // a low tile has room for the label only
        let has_icon = has_icon && (r.h >= 44.0 || label.is_empty());
        let sub = !c.sub.is_empty() && r.h >= 64.0;
        if has_icon {
            let isz = (r.h * 0.4).clamp(16.0, 44.0).min(r.w * 0.6);
            let cy = if label.is_empty() { 0.5 } else if sub { 0.32 } else { 0.38 };
            picture(r.x + r.w / 2.0, r.y + r.h * cy, isz);
        }
        let mid = r.y + r.h * if !has_icon { 0.5 } else if sub { 0.68 } else { 0.8 };
        // shrink a long label before cutting it
        let size = cx.fonts.fit_size(label, size, r.w - 8.0, Weight::Bold).max(9.0);
        cx.fonts.draw_aligned(label, r.x + 3.0, mid + size * 0.35, r.w - 6.0, size, Align::Center, Weight::Bold, cx.fg());
        if sub {
            cx.fonts.draw_aligned(&c.sub, r.x + 4.0, r.y + r.h * 0.86 + 4.0, r.w - 8.0, 11.0, Align::Center, Weight::Regular, cx.muted());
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
                crate::ui::empty::draw(cx, r, &msg);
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
