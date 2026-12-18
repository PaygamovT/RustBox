//! The `obs-*` widgets: scenes, sources, mixer, recording and stream, replay buffer, transition,
//! virtual camera. All talk to the agent's `obsdeck` feed and `obsdeck.control` action.

use macroquad::prelude::*;
use serde_json::{json, Value};

use super::calc::*;
use super::ui::*;
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, rounded_rect};
use crate::ui::text::Weight;
use crate::widgets::computer_apps::common::*;
use crate::widgets::computer_apps::logic::fmt_hms;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("obs-scenes", || Box::new(Scenes::default()));
    reg.register("obs-sources", || Box::new(Sources::default()));
    reg.register("obs-mixer", || Box::new(Mixer::default()));
    reg.register("obs-recording", || Box::new(Recording::default()));
    reg.register("obs-replay", || Box::new(Replay::default()));
    reg.register("obs-transition", || Box::new(Transition::default()));
    reg.register("obs-camera", || Box::new(Camera::default()));
}

fn op(name: &str, extra: Value) -> Action {
    let mut args = json!({ "op": name });
    if let (Some(a), Some(e)) = (args.as_object_mut(), extra.as_object()) {
        a.extend(e.clone());
    }
    Action::with_args("obsdeck.control", args)
}

macro_rules! tap_impl {
    () => {
        fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
            let control = cx.view.opt_bool("control", false);
            self.pad.tap(cx, pos, control)
        }
    };
}

// ------------------------------------------------------------------ scenes

#[derive(Default)]
struct Scenes {
    pad: Pad,
}

impl WidgetImpl for Scenes {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.pad.clear();
        let r = header(cx, w, cx.inner(rect));
        let Some(d) = obs_data(cx, w, r) else { return };
        let scenes = d["scenes"].as_array().cloned().unwrap_or_default();
        if scenes.is_empty() {
            return message(cx, r, "OBS has no scenes");
        }
        for (c, s) in grid_cells(r, scenes.len(), 110.0, 44.0, GAP, 4).into_iter().zip(&scenes) {
            let name = s.as_str().unwrap_or("");
            pad_button(cx, &mut self.pad, w, c, name, d["scene"] == *s, true, op("scene", json!({ "scene": name })), None);
        }
    }
    tap_impl!();
}

// ------------------------------------------------------------------ sources

#[derive(Default)]
struct Sources {
    pad: Pad,
}

impl WidgetImpl for Sources {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.pad.clear();
        let r = header(cx, w, cx.inner(rect));
        let Some(d) = obs_data(cx, w, r) else { return };
        let items = d["sources"].as_array().cloned().unwrap_or_default();
        if items.is_empty() {
            return message(cx, r, "No sources in the current scene");
        }
        for (c, s) in grid_cells(r, items.len(), 150.0, 40.0, GAP, 3).into_iter().zip(&items) {
            let on = s["enabled"] == true;
            let label = format!("{} {}", if on { "\u{25CF}" } else { "\u{25CB}" }, s["name"].as_str().unwrap_or(""));
            pad_button(cx, &mut self.pad, w, c, &label, on, true, op("source", json!({ "id": s["id"], "enabled": !on })), None);
        }
    }
    tap_impl!();
}

// ------------------------------------------------------------------ mixer

#[derive(Default)]
struct Mixer {
    pad: Pad,
}

fn track(cx: &DrawCtx, r: Rect, pos: Option<f32>, muted: bool, vertical: bool) {
    let thick = 10.0;
    let t = if vertical { Rect::new(r.x + (r.w - thick) / 2.0, r.y, thick, r.h) } else { Rect::new(r.x, r.y + (r.h - thick) / 2.0, r.w, thick) };
    rounded_rect(t, thick / 2.0, cx.track());
    let Some(p) = pos else { return };
    let col = if muted { cx.muted() } else { cx.accent() };
    let (fill, knob) = if vertical {
        let h = t.h * p;
        (Rect::new(t.x, t.bottom() - h, t.w, h), (t.x + t.w / 2.0, t.bottom() - h))
    } else {
        let wd = t.w * p;
        (Rect::new(t.x, t.y, wd, t.h), (t.x + wd, t.y + t.h / 2.0))
    };
    if fill.w > 0.0 && fill.h > 0.0 {
        rounded_rect(fill, thick / 2.0, col);
    }
    circle(knob.0, knob.1, 9.0, col);
    circle(knob.0, knob.1, 4.0, C_WHITE);
}

impl WidgetImpl for Mixer {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.pad.clear();
        let r = header(cx, w, cx.inner(rect));
        let Some(d) = obs_data(cx, w, r) else { return };
        let inputs = d["inputs"].as_array().cloned().unwrap_or_default();
        if inputs.is_empty() {
            return message(cx, r, "No OBS inputs found");
        }
        let vertical = w.opt_str("layout") == Some("vertical");
        let n = inputs.len();
        if vertical {
            let cw = (r.w / n as f32).clamp(54.0, 120.0).min(r.w / n as f32);
            for (i, inp) in inputs.iter().enumerate() {
                let c = Rect::new(r.x + i as f32 * cw, r.y, cw - GAP, r.h);
                if c.right() > r.right() + 0.5 {
                    break;
                }
                let name = inp["name"].as_str().unwrap_or("");
                text_center(cx, name, c.x + c.w / 2.0, c.y + 8.0, 12.0, c.w, Weight::Bold, cx.fg());
                let muted = inp["muted"] == true;
                let mb = Rect::new(c.x, c.bottom() - 32.0, c.w, 32.0);
                let tr = Rect::new(c.x + c.w / 2.0 - 16.0, c.y + 26.0, 32.0, (mb.y - c.y - 62.0).max(20.0));
                let pos = db_to_pos(inp["db"].as_f64());
                track(cx, tr, pos, muted, true);
                if pos.is_some() {
                    self.pad.add_track(tr, op("volume", json!({ "input": name })), true);
                }
                text_center(cx, &fmt_db(inp["db"].as_f64()), c.x + c.w / 2.0, mb.y - 14.0, 11.0, c.w, Weight::Regular, cx.muted());
                pad_button(cx, &mut self.pad, w, mb, if muted { "Muted" } else { "Mute" }, muted, inp["muted"].is_boolean(), op("mute", json!({ "input": name })), None);
            }
        } else {
            let row_h = (r.h / n as f32).clamp(40.0, 60.0);
            for (i, inp) in inputs.iter().enumerate() {
                let c = Rect::new(r.x, r.y + i as f32 * row_h, r.w, row_h - 4.0);
                if c.bottom() > r.bottom() + 0.5 {
                    break;
                }
                let name = inp["name"].as_str().unwrap_or("");
                let muted = inp["muted"] == true;
                let narrow = c.w < 240.0;
                let mw = if narrow { 56.0 } else { 70.0 };
                text_mid(cx, name, c.x, c.y + 9.0, 13.0, c.w - mw - if narrow { 10.0 } else { 90.0 }, Weight::Bold, cx.fg());
                if !narrow {
                    text_right(cx, &fmt_db(inp["db"].as_f64()), c.right() - mw - 8.0, c.y + 9.0, 12.0, 80.0, Weight::Regular, cx.muted());
                }
                let mb = Rect::new(c.right() - mw, c.y + 2.0, mw, c.h - 2.0);
                let tr = Rect::new(c.x + 4.0, c.y + 20.0, c.w - mw - 16.0, (c.h - 20.0).max(18.0));
                let pos = db_to_pos(inp["db"].as_f64());
                track(cx, tr, pos, muted, false);
                if pos.is_some() {
                    self.pad.add_track(tr, op("volume", json!({ "input": name })), false);
                }
                pad_button(cx, &mut self.pad, w, mb, if muted { "Muted" } else { "Mute" }, muted, inp["muted"].is_boolean(), op("mute", json!({ "input": name })), None);
            }
        }
    }
    tap_impl!();
}

// ------------------------------------------------------------------ recording and stream

#[derive(Default)]
struct Recording {
    pad: Pad,
}

impl WidgetImpl for Recording {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.pad.clear();
        let r = header(cx, w, cx.inner(rect));
        let Some(d) = obs_data(cx, w, r) else { return };
        let (live, rec, paused) = (d["streaming"] == true, d["recording"] == true, d["paused"] == true);
        let chip_w = (r.w - GAP) / 2.0;
        let chip_h = (r.h * 0.34).clamp(34.0, 70.0);
        for (i, (label, on, ms, col)) in [("REC", rec, &d["record_ms"], if paused { C_AMBER } else { C_RED }), ("LIVE", live, &d["stream_ms"], C_RED)].iter().enumerate() {
            let c = Rect::new(r.x + i as f32 * (chip_w + GAP), r.y, chip_w, chip_h);
            rounded_rect(c, 10.0, if *on { *col } else { cx.track() });
            let fg = if *on { C_WHITE } else { cx.muted() };
            let t = if *on { fmt_hms(ms.as_u64().unwrap_or(0)) } else { "off".into() };
            if chip_h >= 50.0 {
                text_center(cx, label, c.x + c.w / 2.0, c.y + c.h * 0.3, 12.0, c.w, Weight::Bold, fg);
                text_fit_center(cx, &t, c.x + c.w / 2.0, c.y + c.h * 0.66, 24.0, c.w - 12.0, Weight::Bold, fg);
            } else {
                text_mid(cx, label, c.x + 10.0, c.y + c.h / 2.0, 12.0, 40.0, Weight::Bold, fg);
                text_right(cx, &t, c.right() - 8.0, c.y + c.h / 2.0, 15.0, c.w - 52.0, Weight::Bold, fg);
            }
        }
        let rest = Rect::new(r.x, r.y + chip_h + GAP, r.w, r.bottom() - r.y - chip_h - GAP);
        if rest.h < 28.0 {
            return;
        }
        let bh = rest.h.min(52.0);
        let cells = if rest.w >= 300.0 { grid_cells(rest, 3, 90.0, bh, GAP, 3) } else { grid_cells(rest, 3, 120.0, 36.0, GAP, 1) };
        let items: [(&str, bool, bool, Action, Option<&str>); 3] = [
            (if rec { "Stop rec" } else { "Record" }, rec && !paused, true, op("record", json!({})), None),
            (if paused { "Resume" } else { "Pause" }, paused, rec, op("pause", json!({})), None),
            (if live { "Stop live" } else { "Go live" }, live, true, op("stream", json!({})), if live { None } else { Some("Tap again to go live") }),
        ];
        for (c, (label, on, enabled, action, confirm)) in cells.into_iter().zip(items) {
            pad_button(cx, &mut self.pad, w, c, label, on, enabled, action, confirm);
        }
    }
    tap_impl!();
}

// ------------------------------------------------------------------ replay buffer

#[derive(Default)]
struct Replay {
    pad: Pad,
}

impl WidgetImpl for Replay {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.pad.clear();
        let r = header(cx, w, cx.inner(rect));
        let Some(d) = obs_data(cx, w, r) else { return };
        if d["available"] != true {
            return message(cx, r, "The replay buffer is not enabled in OBS (Settings > Output > Replay Buffer)");
        }
        let active = d["active"] == true;
        text_center(cx, if active { "Replay buffer running" } else { "Replay buffer stopped" }, r.x + r.w / 2.0, r.y + 10.0, 13.0, r.w, Weight::Regular, cx.muted());
        let body = Rect::new(r.x, r.y + 24.0, r.w, (r.h - 24.0).max(0.0));
        let cols = if body.w >= body.h * 1.4 { 2 } else { 1 };
        for (c, (label, on, enabled, o)) in grid_cells(body, 2, 100.0, 56.0, GAP, cols).into_iter().zip([
            (if active { "Stop" } else { "Start" }, active, true, "replay"),
            ("Save replay", false, active, "save"),
        ]) {
            pad_button(cx, &mut self.pad, w, c, label, on, enabled, op(o, json!({})), None);
        }
    }
    tap_impl!();
}

// ------------------------------------------------------------------ transition

#[derive(Default)]
struct Transition {
    pad: Pad,
}

impl WidgetImpl for Transition {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.pad.clear();
        let r = header(cx, w, cx.inner(rect));
        let Some(d) = obs_data(cx, w, r) else { return };
        let list = d["transitions"].as_array().cloned().unwrap_or_default();
        let duration = d["duration"].as_u64().filter(|_| d["fixed"] != true);
        let foot = if r.h >= 90.0 { 40.0 } else { 0.0 };
        let top = Rect::new(r.x, r.y, r.w, r.h - foot - if foot > 0.0 { GAP } else { 0.0 });
        for (c, t) in grid_cells(top, list.len(), 100.0, 40.0, GAP, 4).into_iter().zip(&list) {
            let name = t.as_str().unwrap_or("");
            pad_button(cx, &mut self.pad, w, c, name, d["transition"] == *t, true, op("transition", json!({ "name": name })), None);
        }
        if foot > 0.0 {
            let y = r.bottom() - foot;
            let bw = 56.0;
            let (minus, plus) = (Rect::new(r.x, y, bw, foot), Rect::new(r.right() - bw, y, bw, foot));
            let cur = duration.unwrap_or(0);
            pad_button(cx, &mut self.pad, w, minus, "-", false, duration.is_some(), op("duration", json!({ "ms": step_duration(cur, false) })), None);
            pad_button(cx, &mut self.pad, w, plus, "+", false, duration.is_some(), op("duration", json!({ "ms": step_duration(cur, true) })), None);
            let label = duration.map_or("no duration".to_string(), |ms| format!("{ms} ms"));
            text_center(cx, &label, r.x + r.w / 2.0, y + foot / 2.0, 16.0, r.w - 2.0 * bw - 12.0, Weight::Bold, cx.fg());
        }
    }
    tap_impl!();
}

// ------------------------------------------------------------------ virtual camera

#[derive(Default)]
struct Camera {
    pad: Pad,
}

impl WidgetImpl for Camera {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.pad.clear();
        let r = header(cx, w, cx.inner(rect));
        let Some(d) = obs_data(cx, w, r) else { return };
        if d["available"] != true {
            return message(cx, r, "The virtual camera is not available in this OBS");
        }
        let active = d["active"] == true;
        let b = Rect::new(r.x, r.y, r.w, r.h.clamp(36.0, 90.0));
        let b = Rect::new(b.x, r.y + (r.h - b.h) / 2.0, b.w, b.h);
        pad_button(cx, &mut self.pad, w, b, if active { "Stop camera" } else { "Start camera" }, active, true, op("camera", json!({})), None);
    }
    tap_impl!();
}
