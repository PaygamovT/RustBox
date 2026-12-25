//! `meeting-controls`, `meeting-profile`, `focus-profile`, `meeting-status`, `meeting-timer`,
//! `discord-controls` and `presentation`.

use macroquad::prelude::*;
use serde_json::json;

use super::calc::*;
use super::ui::*;
use crate::core::layout::Rect;
use crate::ui::pace;
use crate::ui::shapes::{circle, rounded_rect};
use crate::ui::text::Weight;
use crate::widgets::computer_apps::common::*;
use crate::widgets::computer_apps::logic::discord_message;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("meeting-controls", || Box::new(Controls::default()));
    reg.register("meeting-profile", || Box::new(Profiles::default()));
    reg.register("focus-profile", || Box::new(Profiles::default()));
    reg.register("meeting-status", || Box::new(Status));
    reg.register("meeting-timer", || Box::new(Timer::default()));
    reg.register("discord-controls", || Box::new(Discord::default()));
    reg.register("presentation", || Box::new(Presentation::default()));
}

macro_rules! tap_impl {
    () => {
        fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
            let control = cx.view.opt_bool("control", false);
            self.pad.tap(cx, pos, control)
        }
    };
}

// ------------------------------------------------------------------ meeting controls

#[derive(Default)]
struct Controls {
    pad: Pad,
}

impl WidgetImpl for Controls {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.pad.clear();
        let r = header(cx, w, cx.inner(rect));
        let app = w.opt_str("app").filter(|a| !a.is_empty()).unwrap_or("zoom");
        let slots = meeting_slots(app, |s| w.opt_str(&format!("{s}_keys")).is_some_and(|k| !k.trim().is_empty()));
        if slots.is_empty() {
            return message(cx, r, "Enter the shortcuts in the widget settings");
        }
        let od = feed_data(w, "onair");
        let in_use = |k: &str| od.is_some_and(|d| d[k]["active"] == true);
        for (c, (slot, label)) in grid_cells(r, slots.len(), 96.0, 48.0, GAP, 3).into_iter().zip(slots) {
            let on = (slot == "mic" && in_use("mic")) || (slot == "camera" && in_use("camera"));
            let text = if on { format!("{label} \u{00B7} live") } else { label.to_string() };
            let confirm = (slot == "leave").then_some("Tap again to leave the call");
            pad_button(cx, &mut self.pad, w, c, &text, on, true, Action::with_args("meeting.key", json!({ "slot": slot })), confirm);
        }
    }
    tap_impl!();
}

// ------------------------------------------------------------------ profiles

#[derive(Default)]
struct Profiles {
    pad: Pad,
}

impl WidgetImpl for Profiles {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.pad.clear();
        let r = header(cx, w, cx.inner(rect));
        let names = profile_names(w.opt_str("profiles").unwrap_or(""));
        if names.is_empty() {
            return message(cx, r, "Write your routines in the widget settings (Name: step; step)");
        }
        for (c, n) in grid_cells(r, names.len(), 130.0, 52.0, GAP, 3).into_iter().zip(&names) {
            pad_button(cx, &mut self.pad, w, c, n, false, true, Action::with_args("profile.run", json!({ "name": n })), None);
        }
    }
    tap_impl!();
}

// ------------------------------------------------------------------ status

struct Status;

impl WidgetImpl for Status {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = header(cx, w, cx.inner(rect));
        let od = feed_data(w, "onair");
        let obs = feed_data(w, "obs").filter(|d| d["connected"] == true);
        let dev = |k: &str| -> (bool, String) {
            match od {
                None => (false, "...".into()),
                Some(d) if d[k]["supported"] != true => (false, "n/a".into()),
                Some(d) if d[k]["active"] == true => {
                    let apps: Vec<&str> = d[k]["apps"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
                    (true, if apps.is_empty() { "in use".into() } else { apps.join(", ") })
                }
                Some(_) => (false, "off".into()),
            }
        };
        let (mic, cam) = (dev("mic"), dev("camera"));
        let rec = match obs {
            None => (false, "OBS off".to_string(), "REC"),
            Some(d) if d["recording"] == true => (true, if d["paused"] == true { "paused".into() } else { "recording".into() }, "REC"),
            Some(d) if d["streaming"] == true => (true, "streaming".into(), "LIVE"),
            Some(_) => (false, "idle".into(), "REC"),
        };
        let tiles = [("MIC", mic.0, mic.1), ("CAM", cam.0, cam.1), (rec.2, rec.0, rec.1)];
        let wide = r.w >= r.h * 1.3;
        let n = 3.0;
        for (i, (label, on, sub)) in tiles.iter().enumerate() {
            let i = i as f32;
            let c = if wide {
                let cw = (r.w - GAP * (n - 1.0)) / n;
                Rect::new(r.x + i * (cw + GAP), r.y, cw, r.h)
            } else {
                let ch = (r.h - GAP * (n - 1.0)) / n;
                Rect::new(r.x, r.y + i * (ch + GAP), r.w, ch)
            };
            if *on {
                pace::want(12.0);
            }
            let pulse = if *on { 0.88 + 0.12 * (w.time as f32 * 3.0).sin() } else { 1.0 };
            let fill = if *on { Color::new(C_RED.r * pulse, C_RED.g, C_RED.b, 1.0) } else { cx.track() };
            let fg = if *on { C_WHITE } else { cx.muted() };
            rounded_rect(c, 12.0, fill);
            if wide || c.h >= 54.0 {
                tile(cx, c, label, sub, fill, fg);
            } else {
                circle(c.x + 14.0, c.y + c.h / 2.0, 5.0, fg);
                let half = (c.w - 32.0) / 2.0;
                let ls = cx.fonts.fit_size(label, 14.0, half.max(38.0), Weight::Bold);
                let lw = cx.fonts.width(label, ls, Weight::Bold);
                text_mid(cx, label, c.x + 25.0, c.y + c.h / 2.0, ls, lw + 1.0, Weight::Bold, fg);
                let room = c.w - 25.0 - lw - 14.0;
                let ss = cx.fonts.fit_size(sub, 13.0, room, Weight::Regular).max(9.0);
                text_right(cx, sub, c.right() - 8.0, c.y + c.h / 2.0, ss, room + 1.0, Weight::Regular, fg);
            }
        }
    }
}

// ------------------------------------------------------------------ timer

#[derive(Default)]
struct Timer {
    pad: Pad,
}

impl WidgetImpl for Timer {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.pad.clear();
        let r = header(cx, w, cx.inner(rect));
        let Some(d) = feed_data(w, "meetingtimer") else {
            return message(cx, r, &feed_error(w).unwrap_or_else(|| "Waiting for the PC...".into()));
        };
        let (ms, running) = (d["elapsed_ms"].as_u64().unwrap_or(0), d["running"] == true);
        let minutes = w.opt_f64("minutes", 30.0);
        let over = overtime(ms, minutes);
        let bh = if r.h >= 90.0 { 44.0 } else { 0.0 };
        let clock = Rect::new(r.x, r.y, r.w, r.h - bh - if bh > 0.0 { GAP } else { 0.0 });
        let col = if over.is_some() { C_RED } else { cx.fg() };
        let size = (clock.h * 0.55).clamp(18.0, 64.0);
        text_fit_center(cx, &fmt_clock(ms), clock.x + clock.w / 2.0, clock.y + clock.h * 0.42, size, clock.w - 8.0, Weight::Bold, col);
        let sub = match over {
            Some(o) => format!("overtime +{}", fmt_clock(o)),
            None if running => format!("of {} min", minutes as u64),
            None => "paused".to_string(),
        };
        if clock.h >= 60.0 {
            text_center(cx, &sub, clock.x + clock.w / 2.0, clock.y + clock.h * 0.42 + size * 0.7, 13.0, clock.w, Weight::Regular, if over.is_some() { C_RED } else { cx.muted() });
        }
        if bh > 0.0 {
            let y = r.bottom() - bh;
            let half = (r.w - GAP) / 2.0;
            pad_button(cx, &mut self.pad, w, Rect::new(r.x, y, half, bh), if running { "Pause" } else { "Start" }, running, true, Action::new("meetingtimer.toggle"), None);
            pad_button(cx, &mut self.pad, w, Rect::new(r.x + half + GAP, y, half, bh), "Reset", false, ms > 0, Action::new("meetingtimer.reset"), None);
        }
    }
    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        // the timer has no `control` option: it only counts time
        self.pad.tap(cx, pos, true)
    }
}

// ------------------------------------------------------------------ discord controls

#[derive(Default)]
struct Discord {
    pad: Pad,
}

impl WidgetImpl for Discord {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.pad.clear();
        let r = header(cx, w, cx.inner(rect));
        let Some(d) = feed_data(w, "discord") else {
            return message(cx, r, &feed_error(w).unwrap_or_else(|| "Waiting for the PC...".into()));
        };
        if let Some(m) = discord_message(d) {
            return message(cx, r, &m);
        }
        let ch = &d["channel"];
        let line = match ch["name"].as_str() {
            Some(n) => format!("{n} ({})", ch["users"].as_array().map_or(0, Vec::len)),
            None => "Not in a voice channel".to_string(),
        };
        let top = if r.h >= 90.0 { 26.0 } else { 0.0 };
        if top > 0.0 {
            text_center(cx, &line, r.x + r.w / 2.0, r.y + 10.0, 14.0, r.w, Weight::Bold, cx.fg());
        }
        let body = Rect::new(r.x, r.y + top, r.w, r.h - top);
        let in_call = ch.is_object();
        let items: [(&str, bool, bool, &str); 3] =
            [("Mute", d["muted"] == true, true, "mute"), ("Deafen", d["deafened"] == true, true, "deafen"), ("Leave", false, in_call, "leave")];
        let cells = if body.w > body.h * 1.2 { grid_cells(body, 3, 70.0, body.h.clamp(36.0, 72.0), GAP, 3) } else { grid_cells(body, 3, 70.0, 44.0, GAP, 1) };
        for (c, (label, on, enabled, o)) in cells.into_iter().zip(items) {
            pad_button(cx, &mut self.pad, w, c, label, on, enabled, Action::with_args("discord.control", json!({ "op": o })), None);
        }
    }
    tap_impl!();
}

// ------------------------------------------------------------------ presentation

#[derive(Default)]
struct Presentation {
    pad: Pad,
}

impl WidgetImpl for Presentation {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.pad.clear();
        let r = header(cx, w, cx.inner(rect));
        // narrow and tall (portrait): Start / Blank / End stack under the two big buttons
        let stacked = r.w < 220.0 && r.h >= 230.0;
        let small_h = if stacked {
            3.0 * 36.0 + 2.0 * GAP
        } else if r.h >= 110.0 {
            40.0
        } else {
            0.0
        };
        let big = Rect::new(r.x, r.y, r.w, r.h - small_h - if small_h > 0.0 { GAP } else { 0.0 });
        let act = |o: &str| Action::with_args("presentation.control", json!({ "op": o }));
        let half = (big.w - GAP) / 2.0;
        pad_button(cx, &mut self.pad, w, Rect::new(big.x, big.y, half, big.h), "Prev", false, true, act("prev"), None);
        pad_button(cx, &mut self.pad, w, Rect::new(big.x + half + GAP, big.y, half, big.h), "Next", false, true, act("next"), None);
        if small_h > 0.0 {
            let y = r.bottom() - small_h;
            let third = (r.w - 2.0 * GAP) / 3.0;
            for (i, (label, o)) in [("Start", "start"), ("Blank", "blank"), ("End", "end")].iter().enumerate() {
                let c = if stacked {
                    Rect::new(r.x, y + i as f32 * (36.0 + GAP), r.w, 36.0)
                } else {
                    Rect::new(r.x + i as f32 * (third + GAP), y, third, small_h)
                };
                pad_button(cx, &mut self.pad, w, c, label, false, true, act(o), None);
            }
        }
    }
    tap_impl!();
}
