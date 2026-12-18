//! Button and status widgets: `panic-mute`, `mics-camera-off`, `push-to-talk`, `audio-meter`,
//! `audio-ducking`, `pc-listen`.

use macroquad::prelude::{Color, Vec2, WHITE};
use serde_json::{json, Value};

use super::faders::MeterPlay;
use super::kit::*;
use super::model::*;
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, color, rounded_rect};
use crate::ui::text::Weight;
use crate::widgets::media_input::capture;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("panic-mute", || Box::new(BigButton::default()));
    reg.register("mics-camera-off", || Box::new(BigButton::default()));
    reg.register("push-to-talk", || Box::new(PushToTalk::default()));
    reg.register("audio-meter", || Box::new(Levels::default()));
    reg.register("audio-ducking", || Box::new(Ducking));
    reg.register("pc-listen", || Box::new(Listen::default()));
}

fn arr(d: &Value, key: &str) -> Vec<Value> {
    d[key].as_array().cloned().unwrap_or_default()
}

fn red() -> Color {
    color([0xd6, 0x3b, 0x2f])
}

// ------------------------------------------------------------------ panic mute / mics off

/// A large single-purpose button; its look depends on the widget kind.
#[derive(Default)]
struct BigButton {
    hits: Hits,
}

impl WidgetImpl for BigButton {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = with_title(cx, cx.inner(rect), w);
        self.hits.clear();
        let Some(d) = data_or_note(cx, r, w, "audio-devices", "mute") else { return };
        let panic = w.widget.kind == "panic-mute";
        let outs = arr(d, "outputs");
        let ins = arr(d, "inputs");
        let all_muted = |v: &[Value]| !v.is_empty() && v.iter().all(|x| x["muted"] == json!(true));
        let (active, big, small, action) = if panic {
            let on = d["panic"] == json!(true) || (all_muted(&outs) && all_muted(&ins));
            (on, if on { "MUTED" } else { "MUTE ALL" }, if on { "Tap to restore" } else { "Speakers and microphones" }, Action::with_args("audio.panic", json!({ "on": !on })))
        } else {
            let on = all_muted(&ins);
            (on, if on { "MICS OFF" } else { "MUTE MICS" }, if on { "Camera: not available" } else { "Tap to mute all mics" }, Action::new("audio.micsoff"))
        };
        let bh = (r.h - 28.0).max(30.0).min(r.h);
        let b = Rect::new(r.x, r.y, r.w, bh);
        rounded_rect(b, 14.0, if active { red() } else { cx.track() });
        let mid = b.y + b.h / 2.0;
        let icon = (b.h * 0.34).clamp(18.0, 44.0);
        if panic {
            speaker_icon(b.x + b.w / 2.0, mid - icon * 0.45, icon, true, if active { WHITE } else { cx.fg() });
        } else {
            mic_icon(b.x + b.w / 2.0, mid - icon * 0.45, icon, true, if active { WHITE } else { cx.fg() });
        }
        text_center(cx, big, b.x + b.w / 2.0, mid + icon * 0.7, 16.0, b.w - 10.0, Weight::Bold, if active { WHITE } else { cx.fg() });
        text_center(cx, small, r.x + r.w / 2.0, r.bottom() - 8.0, 12.0, r.w, Weight::Regular, cx.muted());
        self.hits.add(b, action);
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        self.hits.at(pos.x, pos.y)
    }
}

// ------------------------------------------------------------------ push to talk

#[derive(Default)]
struct PushToTalk {
    held: bool,
    sent: f64,
    lv: f32,
    last: f64,
    play: MeterPlay,
}

impl WidgetImpl for PushToTalk {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = with_title(cx, cx.inner(rect), w);
        let Some(d) = data_or_note(cx, r, w, "audio-devices", "push to talk") else { return };
        let ins = arr(d, "inputs");
        let sel = w.opt_str("device").unwrap_or("");
        let Some(dev) = pick_device(&ins, sel) else {
            return note(cx, r, &format!("Microphone \"{sel}\" is not present"));
        };
        let area = Rect::new(r.x, r.y, r.w, (r.h - 22.0).max(40.0));
        let rad = (area.w.min(area.h) / 2.0 - 6.0).max(18.0);
        let (bx, by) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
        let hit = Rect::new(bx - rad, by - rad, rad * 2.0, rad * 2.0);
        // press: open; refresh every second while held; release (or lost pointer): close
        if !self.held && pressed_in(hit, rect) {
            self.held = true;
            self.sent = w.time;
            capture::begin();
            capture::push(w.page, &w.widget.id, "audio.ptt", json!({ "down": true }));
        } else if self.held {
            if !pointer_down() {
                self.held = false;
                capture::end();
                capture::push(w.page, &w.widget.id, "audio.ptt", json!({ "down": false }));
            } else if w.time - self.sent > 1.0 {
                self.sent = w.time;
                capture::push(w.page, &w.widget.id, "audio.ptt", json!({ "down": true }));
            }
        }
        let open = self.held || d["ptt"].as_str() == dev["id"].as_str() && d["ptt"].is_string();
        let muted = dev["muted"].as_bool().unwrap_or(false);
        let dt = (w.time - self.last).clamp(0.0, 0.2) as f32;
        self.last = w.time;
        let target = if muted && !open { 0.0 } else { self.play.levels(w).map(|l| l[1]).unwrap_or(dev["peak"].as_f64().unwrap_or(0.0) as f32 / 100.0) };
        self.lv = smooth(self.lv, target, dt);
        if self.lv > 0.01 {
            circle(bx, by, rad + 6.0 * self.lv + 2.0, Color { a: 0.35, ..level_color(self.lv) });
        }
        round_button(bx, by, rad, if open { cx.accent() } else { cx.track() });
        mic_icon(bx, by, rad * 1.1, !open, if open { WHITE } else { cx.fg() });
        let msg = if open { "Talking..." } else { "Hold to talk" };
        text_center(cx, msg, r.x + r.w / 2.0, r.bottom() - 8.0, 13.0, r.w, Weight::Bold, cx.fg());
    }
}

// ------------------------------------------------------------------ audio meter

#[derive(Default)]
struct Levels {
    play: MeterPlay,
    smooth: [f32; 4],
    peak: [f32; 4],
    last: f64,
}

impl WidgetImpl for Levels {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = with_title(cx, cx.inner(rect), w);
        let Some(dev) = data_or_note(cx, r, w, "audio-devices", "audio levels") else { return };
        let dt = (w.time - self.last).clamp(0.0, 0.2) as f32;
        self.last = w.time;
        let sel = w.opt_str("device").unwrap_or("").to_string();
        let live = self.play.channels(w);
        // rows: label, level index
        let mut rows: Vec<(String, f32, f32)> = Vec::new();
        let outs = arr(dev, "outputs");
        let ins = arr(dev, "inputs");
        if sel.trim().is_empty() {
            let l = live.unwrap_or([0.0; 4]);
            for (i, name) in ["Output left", "Output right", "Microphone left", "Microphone right"].iter().enumerate() {
                self.smooth[i] = smooth(self.smooth[i], l[i], dt);
                self.peak[i] = hold(self.peak[i], self.smooth[i], dt);
                rows.push((name.to_string(), self.smooth[i], self.peak[i]));
            }
        } else if let Some(d) = pick_device(&outs, &sel).or_else(|| pick_device(&ins, &sel)) {
            let t = d["peak"].as_f64().unwrap_or(0.0) as f32 / 100.0;
            self.smooth[0] = smooth(self.smooth[0], t, dt);
            self.peak[0] = hold(self.peak[0], self.smooth[0], dt);
            rows.push((d["name"].as_str().unwrap_or("?").to_string(), self.smooth[0], self.peak[0]));
        } else {
            return note(cx, r, &format!("Device \"{sel}\" is not present"));
        }
        let vertical = w.opt_str("meterStyle") == Some("vertical");
        let n = rows.len();
        if vertical {
            let cw = r.w / n as f32;
            for (i, (name, l, p)) in rows.iter().enumerate() {
                let x = r.x + cw * i as f32;
                let bar = Rect::new(x + cw / 2.0 - (cw * 0.25).clamp(6.0, 20.0) / 2.0, r.y + 4.0, (cw * 0.25).clamp(6.0, 20.0), (r.h - 30.0).max(20.0));
                meter(cx, bar, true, *l, Some(*p));
                text_center(cx, name.rsplit(' ').next().unwrap_or(name), x + cw / 2.0, r.bottom() - 10.0, 11.0, cw, Weight::Regular, cx.muted());
            }
        } else {
            let rh = (r.h / n as f32).clamp(26.0, 48.0);
            for (i, (name, l, p)) in rows.iter().enumerate() {
                let y = r.y + rh * i as f32;
                if y + rh > r.bottom() + 1.0 {
                    break;
                }
                text_left(cx, name, r.x, y + 8.0, 12.0, r.w, Weight::Regular, cx.muted());
                meter(cx, Rect::new(r.x, y + 16.0, r.w, 8.0), false, *l, Some(*p));
            }
        }
    }
}

// ------------------------------------------------------------------ ducking

struct Ducking;
impl WidgetImpl for Ducking {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = with_title(cx, cx.inner(rect), w);
        let Some(d) = data_or_note(cx, r, w, "audio-duck", "ducking") else { return };
        let active = d["active"] == json!(true);
        let level = d["level"].as_u64().unwrap_or(25);
        let (mx, my) = (r.x + r.w / 2.0, r.y + r.h * 0.38);
        let rad = (r.h * 0.2).clamp(14.0, 34.0);
        round_button(mx, my, rad, if active { cx.accent() } else { cx.track() });
        mic_icon(mx, my, rad * 1.1, false, if active { WHITE } else { cx.fg() });
        let msg = if active { format!("Ducking to {level}%") } else { "Waiting for the microphone".to_string() };
        text_center(cx, &msg, mx, my + rad + 18.0, 14.0, r.w, Weight::Bold, cx.fg());
        let apps: Vec<String> = arr(d, "apps").iter().filter_map(|a| a.as_str().map(str::to_string)).collect();
        if active && !apps.is_empty() {
            text_center(cx, &apps.join(", "), mx, my + rad + 38.0, 12.0, r.w, Weight::Regular, cx.muted());
        } else if !active {
            text_center(cx, &format!("Applications drop to {level}% while you speak"), mx, my + rad + 38.0, 12.0, r.w, Weight::Regular, cx.muted());
        }
    }
}

// ------------------------------------------------------------------ listen to PC audio

#[derive(Default)]
struct Listen {
    play: MeterPlay,
    lv: f32,
    last: f64,
}

impl WidgetImpl for Listen {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = with_title(cx, cx.inner(rect), w);
        if data_or_note(cx, r, w, "audio-meter", "listen").is_none() {
            return;
        }
        let dt = (w.time - self.last).clamp(0.0, 0.2) as f32;
        self.last = w.time;
        self.lv = smooth(self.lv, self.play.levels(w).map(|l| l[0]).unwrap_or(0.0), dt);
        let (mx, my) = (r.x + r.w / 2.0, r.y + r.h * 0.34);
        let rad = (r.h * 0.2).clamp(14.0, 34.0);
        round_button(mx, my, rad, cx.track());
        speaker_icon(mx, my, rad * 1.1, false, cx.fg());
        text_center(cx, "PC audio is not streamed to the phone yet", mx, my + rad + 16.0, 13.0, r.w, Weight::Bold, cx.fg());
        meter(cx, Rect::new(r.x + 8.0, my + rad + 30.0, r.w - 16.0, 8.0), false, self.lv, None);
        text_center(cx, "Showing the PC output level", mx, my + rad + 52.0, 11.0, r.w, Weight::Regular, cx.muted());
    }
}
