//! `discord`, `discord-bar`, `discord-chat` and `discord-pings` (feed `discord:...`).

use macroquad::prelude::*;
use serde_json::{json, Value};

use super::common::*;
use super::logic::{discord_message, ticker_index};
use crate::core::layout::Rect;
use crate::ui::shapes::rounded_rect;
use crate::ui::text::Weight;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("discord", || Box::new(Discord::default()));
    reg.register("discord-bar", || Box::new(Bar::default()));
    reg.register("discord-chat", || Box::new(Chat::default()));
    reg.register("discord-pings", || Box::new(Pings::default()));
}

fn control_action(op: &str) -> Action {
    Action::with_args("discord.control", json!({ "op": op }))
}

/// Shared tap handling: a hit is an action, sent only when the widget allows control.
fn tap(hits: &Hits, cx: &mut TapCtx, pos: Vec2, control: bool) -> Option<Action> {
    match hits.at(pos.x, pos.y)? {
        Tap::Act(a) => {
            if !control && a.name != "discord.clear" {
                cx.toast("Turn on control in the widget settings");
                return None;
            }
            Some(a.clone())
        }
        Tap::Local(..) => None,
    }
}

/// Vertical cursor that hands out rows while there is room.
struct Flow {
    y: f32,
    bottom: f32,
}

impl Flow {
    fn take(&mut self, h: f32) -> Option<f32> {
        (self.y + h <= self.bottom + 0.5).then(|| {
            let y = self.y;
            self.y += h;
            y
        })
    }
}

fn users_of(d: &Value) -> Vec<&Value> {
    d["channel"]["users"].as_array().map(|a| a.iter().collect()).unwrap_or_default()
}

// ---------------------------------------------------------------- discord

#[derive(Default)]
struct Discord {
    hits: Hits,
}

impl Discord {
    fn channel_block(&mut self, cx: &DrawCtx, r: Rect, d: &Value, control: bool, buttons: bool) {
        let mut f = Flow { y: r.y, bottom: r.bottom() };
        let name = d["channel"]["name"].as_str();
        if let Some(y) = f.take(26.0) {
            let (title, col) = match name {
                Some(n) => (n, cx.fg()),
                None => ("Not in a voice channel", cx.muted()),
            };
            text_mid(cx, title, r.x, y + 13.0, 15.0, r.w, Weight::Bold, col);
        }
        let btn_h = 32.0;
        let reserve = if buttons && name.is_some() { btn_h + 6.0 } else { 0.0 };
        f.bottom = r.bottom() - reserve;
        let users = users_of(d);
        for (i, u) in users.iter().enumerate() {
            let Some(y) = f.take(24.0) else {
                let left = users.len() - i;
                if let Some(y) = Some(f.y).filter(|y| *y + 14.0 <= r.bottom()) {
                    text_mid(cx, &format!("+{left} more"), r.x, y + 8.0, 12.0, r.w, Weight::Regular, cx.muted());
                }
                break;
            };
            let nm = u["name"].as_str().unwrap_or("?");
            avatar(cx, r.x + 10.0, y + 11.0, 9.0, nm);
            let tag = if u["deaf"].as_bool() == Some(true) { "deaf" } else if u["muted"].as_bool() == Some(true) { "muted" } else { "" };
            let tw = if tag.is_empty() { 0.0 } else { 44.0 };
            text_mid(cx, nm, r.x + 26.0, y + 11.0, 13.0, r.w - 26.0 - tw, Weight::Regular, cx.fg());
            if !tag.is_empty() {
                text_right(cx, tag, r.right(), y + 11.0, 11.0, 40.0, Weight::Regular, C_AMBER);
            }
        }
        if buttons && name.is_some() {
            let y = r.bottom() - btn_h;
            let (m, dfn) = (d["muted"].as_bool() == Some(true), d["deafened"].as_bool() == Some(true));
            let bw = (r.w - 12.0) / 3.0;
            for (i, (label, op, on)) in [("Mute", "mute", m), ("Deafen", "deafen", dfn), ("Leave", "leave", false)].iter().enumerate() {
                let b = Rect::new(r.x + i as f32 * (bw + 6.0), y, bw, btn_h);
                button(cx, b, label, *on, control);
                self.hits.add(b, Tap::Act(control_action(op)));
            }
        }
    }

    fn channels_block(&mut self, cx: &DrawCtx, r: Rect, d: &Value) {
        let mut f = Flow { y: r.y, bottom: r.bottom() };
        if let Some(y) = f.take(20.0) {
            text_mid(cx, "Voice channels", r.x, y + 10.0, 12.0, r.w, Weight::Bold, cx.muted());
        }
        'outer: for g in d["guilds"].as_array().into_iter().flatten() {
            let chans = g["channels"].as_array().cloned().unwrap_or_default();
            if chans.is_empty() {
                continue;
            }
            let Some(y) = f.take(18.0) else { break };
            text_mid(cx, g["name"].as_str().unwrap_or(""), r.x, y + 9.0, 11.0, r.w, Weight::Regular, cx.muted());
            for c in chans {
                let Some(y) = f.take(26.0) else { break 'outer };
                let row = Rect::new(r.x, y, r.w, 24.0);
                let here = d["channel"]["id"] == c["id"];
                rounded_rect(row, 6.0, if here { cx.accent() } else { cx.track() });
                text_mid(cx, c["name"].as_str().unwrap_or(""), row.x + 8.0, row.y + 12.0, 13.0, row.w - 16.0, Weight::Regular, if here { C_WHITE } else { cx.fg() });
                if let Some(id) = c["id"].as_str() {
                    self.hits.add(row, Tap::Act(Action::with_args("discord.control", json!({ "op": "join", "channel_id": id }))));
                }
            }
        }
    }

    fn notes_block(&mut self, cx: &DrawCtx, r: Rect, d: &Value, control: bool) {
        let notes = d["notifications"].as_array().cloned().unwrap_or_default();
        let mut f = Flow { y: r.y, bottom: r.bottom() };
        if let Some(y) = f.take(20.0) {
            text_mid(cx, "Notifications", r.x, y + 10.0, 12.0, r.w, Weight::Bold, cx.muted());
        }
        if notes.is_empty() {
            if let Some(y) = f.take(20.0) {
                text_mid(cx, "none yet", r.x, y + 10.0, 12.0, r.w, Weight::Regular, cx.muted());
            }
        }
        for n in notes.iter().take(6) {
            let Some(y) = f.take(34.0) else { break };
            let row = Rect::new(r.x, y, r.w, 32.0);
            text_mid(cx, n["title"].as_str().or(n["author"].as_str()).unwrap_or(""), row.x, row.y + 9.0, 12.0, row.w, Weight::Bold, cx.fg());
            text_mid(cx, n["body"].as_str().unwrap_or(""), row.x, row.y + 23.0, 12.0, row.w, Weight::Regular, cx.muted());
            if control {
                if let Some(id) = n["channel_id"].as_str().filter(|s| !s.is_empty()) {
                    self.hits.add(row, Tap::Act(Action::with_args("discord.open", json!({ "channel_id": id }))));
                }
            }
        }
    }
}

impl WidgetImpl for Discord {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let r = cx.inner(rect);
        let Some(d) = feed_data(w, "discord") else {
            return message(cx, r, &feed_error(w).unwrap_or_else(|| "Waiting for the PC...".into()));
        };
        if let Some(m) = discord_message(d) {
            return message(cx, r, &m);
        }
        let control = w.opt_bool("control", false);
        let (show_ch, show_n) = (w.opt_bool("channels", true), w.opt_bool("notifications", true));
        let focus = w.opt_str("layout") == Some("focus") && r.w > r.h * 1.2;
        if focus {
            let half = (r.w - 12.0) / 2.0;
            self.channel_block(cx, Rect::new(r.x, r.y, half, r.h), d, control, true);
            let right = Rect::new(r.x + half + 12.0, r.y, half, r.h);
            if show_ch && show_n {
                let top = Rect::new(right.x, right.y, right.w, right.h * 0.55);
                self.channels_block(cx, top, d);
                self.notes_block(cx, Rect::new(right.x, top.bottom() + 4.0, right.w, right.h - top.h - 4.0), d, control);
            } else if show_ch {
                self.channels_block(cx, right, d);
            } else if show_n {
                self.notes_block(cx, right, d, control);
            }
        } else {
            let mut y = r.y;
            let in_channel = d["channel"]["name"].is_string();
            let ch_h = if in_channel { (r.h * 0.45).max(90.0).min(r.h) } else { 30.0 };
            self.channel_block(cx, Rect::new(r.x, y, r.w, ch_h), d, control, true);
            y += ch_h + 6.0;
            let rest = r.bottom() - y;
            if rest > 40.0 && show_ch {
                let h = if show_n { rest * 0.6 } else { rest };
                self.channels_block(cx, Rect::new(r.x, y, r.w, h), d);
                y += h + 4.0;
            }
            if show_n && r.bottom() - y > 64.0 {
                self.notes_block(cx, Rect::new(r.x, y, r.w, r.bottom() - y), d, control);
            }
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let control = cx.view.opt_bool("control", false);
        tap(&self.hits, cx, pos, control)
    }
}

// ---------------------------------------------------------------- bar

#[derive(Default)]
struct Bar {
    hits: Hits,
}

impl WidgetImpl for Bar {
    /// Outside a voice channel or without Discord; a missing set-up is said.
    fn hidden(&mut self, w: &WidgetView) -> bool {
        feed_data(w, "discord").is_some_and(|d| match d["state"].as_str() {
            Some("ok") => !d["channel"]["name"].is_string(),
            state => state == Some("no_app"),
        })
    }

    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let bg = match w.opt_str("backgroundMode").unwrap_or("discord") {
            "theme" => None,
            "custom" => w.opt_str("backgroundColor").and_then(hex),
            _ => Some(Color::new(0.35, 0.4, 0.95, 1.0)),
        };
        let d = feed_data(w, "discord");
        let ok = d.filter(|d| d["state"] == "ok");
        if let Some(c) = bg {
            rounded_rect(rect, cx.radius, c);
        }
        let on_bg = bg.is_some();
        let fg = if on_bg { C_WHITE } else { cx.fg() };
        let r = rect.inset(6.0);
        let Some(d) = ok else {
            let m = d.and_then(discord_message).or_else(|| feed_error(w)).unwrap_or_else(|| "Waiting for the PC...".into());
            return message(cx, r, &m);
        };
        let (m, dfn) = (d["muted"].as_bool() == Some(true), d["deafened"].as_bool() == Some(true));
        if r.h > r.w * 1.4 {
            // tall and narrow (the 12x1 bar on a portrait screen): name on top, buttons stacked below
            let name = d["channel"]["name"].as_str().unwrap_or("");
            let lines = cx.fonts.wrap(name, 11.0, r.w - 2.0, Weight::Bold);
            for (i, l) in lines.iter().take(3).enumerate() {
                text_center(cx, l, r.x + r.w / 2.0, r.y + 8.0 + i as f32 * 13.0, 11.0, r.w, Weight::Bold, fg);
            }
            let bs = (r.w - 2.0).min(38.0);
            let mut y = r.bottom() - bs;
            for (label, op, on) in [("L", "leave", false), ("D", "deafen", dfn), ("M", "mute", m)] {
                if y < r.y + 46.0 {
                    break;
                }
                let b = Rect::new(r.x + (r.w - bs) / 2.0, y, bs, bs);
                rounded_rect(b, 8.0, if on { C_RED } else { Color::new(0.2, 0.24, 0.7, 1.0) });
                text_center(cx, label, b.x + b.w / 2.0, b.y + b.h / 2.0, 14.0, b.w, Weight::Bold, C_WHITE);
                self.hits.add(b, Tap::Act(control_action(op)));
                y -= bs + 4.0;
            }
            return;
        }
        let labels: Vec<(&str, &str, bool)> = if w.opt_bool("callButtons", false) {
            vec![("Mute", "mute", m), ("Deafen", "deafen", dfn)]
        } else {
            vec![("Mute", "mute", m), ("Deafen", "deafen", dfn), ("Leave", "leave", false)]
        };
        let bw = (r.h * 2.3).clamp(54.0, 120.0).min((r.w / 2.0) / labels.len() as f32);
        let mut x = r.right();
        for (label, op, on) in labels.iter().rev() {
            x -= bw;
            let b = Rect::new(x, r.y + 1.0, bw - 4.0, r.h - 2.0);
            let fill = if *on { C_RED } else { Color::new(0.2, 0.24, 0.7, 1.0) };
            rounded_rect(b, (b.h * 0.3).min(10.0), fill);
            let label = if b.w < 46.0 { &label[..1] } else { label };
            text_center(cx, label, b.x + b.w / 2.0, b.y + b.h / 2.0, (b.h * 0.42).clamp(10.0, 14.0), b.w - 4.0, Weight::Bold, C_WHITE);
            self.hits.add(b, Tap::Act(control_action(op)));
        }
        let name = d["channel"]["name"].as_str().unwrap_or("");
        let users = users_of(d);
        let who: Vec<&str> = users.iter().filter_map(|u| u["name"].as_str()).take(4).collect();
        let sub = format!("{} in channel: {}", users.len(), who.join(", "));
        let tw = x - r.x - 8.0;
        if r.h >= 34.0 {
            text_mid(cx, name, r.x + 4.0, r.y + r.h * 0.32, 15.0, tw, Weight::Bold, fg);
            text_mid(cx, &sub, r.x + 4.0, r.y + r.h * 0.72, 12.0, tw, Weight::Regular, fg);
        } else {
            text_mid(cx, &format!("{name}  ({})", users.len()), r.x + 4.0, r.y + r.h / 2.0, 14.0, tw, Weight::Bold, fg);
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let control = cx.view.opt_bool("control", false);
        tap(&self.hits, cx, pos, control)
    }
}

// ---------------------------------------------------------------- chat

#[derive(Default)]
struct Chat {
    hits: Hits,
}

impl WidgetImpl for Chat {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let r = cx.inner(rect);
        let Some(d) = feed_data(w, "discord") else {
            return message(cx, r, &feed_error(w).unwrap_or_else(|| "Waiting for the PC...".into()));
        };
        if let Some(m) = discord_message(d) {
            return message(cx, r, &m);
        }
        let notes = d["notifications"].as_array().cloned().unwrap_or_default();
        if notes.is_empty() {
            return message(cx, r, "No recent messages. DMs and mentions Discord notifies about show up here.");
        }
        let mut f = Flow { y: r.y, bottom: r.bottom() };
        for n in &notes {
            let Some(y) = f.take(44.0) else { break };
            let row = Rect::new(r.x, y, r.w, 42.0);
            rounded_rect(row, 8.0, cx.track());
            let who = n["title"].as_str().filter(|s| !s.is_empty()).or(n["author"].as_str()).unwrap_or("?");
            avatar(cx, row.x + 16.0, row.y + 21.0, 11.0, who);
            text_mid(cx, who, row.x + 34.0, row.y + 12.0, 13.0, row.w - 42.0, Weight::Bold, cx.fg());
            text_mid(cx, n["body"].as_str().unwrap_or(""), row.x + 34.0, row.y + 29.0, 12.5, row.w - 42.0, Weight::Regular, cx.muted());
            if let Some(id) = n["channel_id"].as_str().filter(|s| !s.is_empty()) {
                self.hits.add(row, Tap::Act(Action::with_args("discord.open", json!({ "channel_id": id }))));
            }
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let control = cx.view.opt_bool("control", false);
        tap(&self.hits, cx, pos, control)
    }
}

// ---------------------------------------------------------------- pings

#[derive(Default)]
struct Pings {
    hits: Hits,
    skip: usize,
}

impl WidgetImpl for Pings {
    fn hidden(&mut self, w: &WidgetView) -> bool {
        feed_data(w, "discord").is_some_and(|d| d["state"] == "ok" && d["notifications"].as_array().is_none_or(Vec::is_empty))
    }

    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let d = feed_data(w, "discord").filter(|d| d["state"] == "ok");
        let notes = d.and_then(|d| d["notifications"].as_array().cloned()).unwrap_or_default();
        let r = rect.inset(6.0);
        let btn = (r.h * 1.9).clamp(44.0, 90.0);
        if r.h > r.w * 1.4 && !notes.is_empty() {
            // tall and narrow (portrait): avatar, position, then Next / Clear stacked
            let i = ticker_index(w.time, 4.0, notes.len(), self.skip);
            let who = notes[i]["title"].as_str().filter(|s| !s.is_empty()).or(notes[i]["author"].as_str()).unwrap_or("?");
            rounded_rect(r, 10.0, cx.track());
            avatar(cx, r.x + r.w / 2.0, r.y + 18.0, (r.w * 0.3).min(14.0), who);
            text_center(cx, &format!("{}/{}", i + 1, notes.len()), r.x + r.w / 2.0, r.y + 42.0, 11.0, r.w, Weight::Regular, cx.muted());
            let bh = ((r.h - 56.0) / 2.0 - 3.0).clamp(20.0, 34.0);
            let clear = Rect::new(r.x + 3.0, r.bottom() - bh - 3.0, r.w - 6.0, bh);
            let next = Rect::new(r.x + 3.0, clear.y - bh - 4.0, r.w - 6.0, bh);
            button(cx, next, "Nxt", false, true);
            button(cx, clear, "Clr", false, true);
            self.hits.add(next, Tap::Local("next", 0));
            self.hits.add(clear, Tap::Act(Action::new("discord.clear")));
            return;
        }
        if notes.is_empty() {
            let m = feed_data(w, "discord").and_then(discord_message).unwrap_or_else(|| "No pings".into());
            return message(cx, r, &m);
        }
        let i = ticker_index(w.time, 4.0, notes.len(), self.skip);
        let n = &notes[i];
        let who = n["title"].as_str().filter(|s| !s.is_empty()).or(n["author"].as_str()).unwrap_or("?");
        let line = if w.opt_bool("text", false) { format!("{who}: {}", n["body"].as_str().unwrap_or("")) } else { format!("{who} pinged you") };
        rounded_rect(r, (r.h * 0.3).min(12.0), cx.track());
        avatar(cx, r.x + r.h / 2.0, r.y + r.h / 2.0, r.h * 0.32, who);
        let tx = r.x + r.h + 2.0;
        let counter = r.w > 300.0;
        let title_w = r.w - (tx - r.x) - btn * 2.0 - if counter { 52.0 } else { 10.0 };
        text_mid(cx, &line, tx, r.y + r.h / 2.0, (r.h * 0.4).clamp(11.0, 16.0), title_w, Weight::Bold, cx.fg());
        if counter {
            text_right(cx, &format!("{}/{}", i + 1, notes.len()), r.right() - btn * 2.0 - 8.0, r.y + r.h / 2.0, 11.0, 40.0, Weight::Regular, cx.muted());
        }
        let next = Rect::new(r.right() - btn * 2.0 - 4.0, r.y + 3.0, btn - 2.0, r.h - 6.0);
        let clear = Rect::new(r.right() - btn - 2.0, r.y + 3.0, btn - 2.0, r.h - 6.0);
        button(cx, next, "Next", false, true);
        button(cx, clear, "Clear", false, true);
        self.hits.add(next, Tap::Local("next", 0));
        self.hits.add(clear, Tap::Act(Action::new("discord.clear")));
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        match self.hits.at(pos.x, pos.y)? {
            Tap::Local("next", _) => {
                self.skip += 1;
                None
            }
            Tap::Act(a) => {
                self.skip = 0;
                let _ = cx;
                Some(a.clone())
            }
            Tap::Local(..) => None,
        }
    }
}
