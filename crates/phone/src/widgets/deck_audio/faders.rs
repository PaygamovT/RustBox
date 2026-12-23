//! Fader based widgets: `audio-mixer`, `app-volume`, `device-volume`, `audio-balance`,
//! `microphone`, `brightness`, `equalizer`.

use macroquad::prelude::Vec2;
use serde_json::{json, Value};

use super::kit::*;
use super::model::*;
use crate::core::i18n::t;
use crate::core::layout::Rect;
use crate::ui::pace;
use crate::ui::text::Weight;
use crate::widgets::media_input::model::SpectrumPlayer;
use crate::widgets::{Action, DrawCtx, SwipeDir, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("audio-mixer", || Box::new(Mixer::default()));
    reg.register("app-volume", || Box::new(Mixer::default()));
    reg.register("device-volume", || Box::new(DeviceVolume::default()));
    reg.register("audio-balance", || Box::new(Balance::default()));
    reg.register("microphone", || Box::new(Microphone::default()));
    reg.register("brightness", || Box::new(Brightness::default()));
    reg.register("equalizer", || Box::new(Equalizer::default()));
}

fn vertical_layout(w: &WidgetView) -> bool {
    w.opt_str("layout") == Some("vertical")
}

fn meter_vertical(w: &WidgetView) -> bool {
    w.opt_str("meterStyle") == Some("vertical")
}

fn tap(bank: &Bank, pos: Vec2) -> Option<Action> {
    bank.hits.at(pos.x, pos.y)
}

fn arr(d: &Value, key: &str) -> Vec<Value> {
    d[key].as_array().cloned().unwrap_or_default()
}

// ------------------------------------------------------------------ application faders

#[derive(Default)]
struct Mixer {
    bank: Bank,
    page: usize,
    pages: usize,
    /// The page number in the header; a tap shows the next page.
    next: Option<Rect>,
}

/// The PC's own volume, then one fader per program. Its key cannot be a program name.
const MASTER: &str = "<master>";

fn mixer_items(d: &Value, pinned: &str) -> Vec<Fader> {
    let fader = |key: String, label: String, s: &Value, action, mute| Fader {
        key,
        label,
        value: Scale::Percent.position(s["volume"].as_f64().unwrap_or(0.0)),
        muted: s["muted"].as_bool().unwrap_or(false),
        peak: Some(s["peak"].as_f64().unwrap_or(0.0) as f32 / 100.0),
        scale: Scale::Percent,
        icon_mic: false,
        action,
        level_key: "level",
        args: json!({}),
        mute: Some((mute, json!({}))),
        centre: false,
    };
    let mut items = Vec::new();
    if pinned.is_empty() && d["master"].is_object() {
        let m = &d["master"];
        let mut f = fader(MASTER.into(), t("p.volume.master").into(), m, "audio.volume", "audio.mute");
        f.mute = Some(("audio.mute", json!({ "muted": !f.muted })));
        items.push(f);
    }
    for s in arr(d, "sessions") {
        let app = s["app"].as_str().unwrap_or("?").to_string();
        if !pinned.is_empty() && !same_app(&app, pinned) {
            continue;
        }
        let label = if app == "System sounds" { t("p.volume.system").to_string() } else { app.clone() };
        let mut f = fader(app.clone(), label, &s, "audio.app.volume", "audio.app.mute");
        f.args = json!({ "app": app });
        f.mute = Some(("audio.app.mute", json!({ "app": app })));
        items.push(f);
    }
    items
}

impl WidgetImpl for Mixer {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let full = cx.inner(rect);
        let r = control_title(cx, full, w, "sliders", "p.mixer");
        self.bank.hits.clear();
        self.next = None;
        self.pages = 1;
        let Some(d) = data_or_note(cx, r, w, "audio-sessions", "mixer") else { return };
        let pinned = w.opt_str("application").unwrap_or("").trim().to_string();
        let items = mixer_items(d, &pinned);
        if items.is_empty() {
            let t = if pinned.is_empty() { "No application is playing sound".to_string() } else { format!("{pinned} is not playing sound") };
            return note(cx, r, &t);
        }
        let vertical = vertical_layout(w);
        // a small tile gives its one control the whole width; the others are a swipe away
        let small = !vertical && r.w < 185.0 && r.h < 88.0;
        let per = if small { 1 } else { bank_layout(r, items.len(), vertical, true).len().max(1) };
        self.pages = items.len().div_ceil(per);
        self.page = self.page.min(self.pages - 1);
        if self.pages > 1 && r.y > full.y {
            let head = Rect::new(full.x, full.y, full.w, r.y - full.y);
            text_right(cx, &format!("{}/{}", self.page + 1, self.pages), head.x, head.y + 7.0, 10.0, head.w, Weight::Regular, cx.muted());
            self.next = Some(head);
        }
        let first = self.page * per;
        let shown = &items[first..items.len().min(first + per)];
        self.bank.draw(cx, rect, r, w, shown, vertical, meter_vertical(w), true);
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        if self.next.is_some_and(|r| r.contains(pos.x, pos.y)) {
            self.page = (self.page + 1) % self.pages.max(1);
            return None;
        }
        tap(&self.bank, pos)
    }

    fn on_swipe(&mut self, _cx: &mut TapCtx, _rect: Rect, _pos: Vec2, dir: SwipeDir) -> Option<Action> {
        let step = if dir == SwipeDir::Up { 1 } else { self.pages.max(1) - 1 };
        self.page = (self.page + step) % self.pages.max(1);
        None
    }
}

// ------------------------------------------------------------------ device faders

/// The live level of the default output / microphone, played back from the meter feed's frames.
#[derive(Default)]
pub struct MeterPlay {
    player: SpectrumPlayer,
}

impl MeterPlay {
    /// `[out, mic]` levels `0..=1`.
    pub fn levels(&mut self, w: &WidgetView) -> Option<[f32; 2]> {
        let l = self.channels(w)?;
        Some([l[0].max(l[1]), l[2].max(l[3])])
    }

    /// `[out left, out right, mic left, mic right]` levels `0..=1`.
    pub fn channels(&mut self, w: &WidgetView) -> Option<[f32; 4]> {
        let (d, rev) = feed(w, "audio-meter")?;
        if d["supported"] == json!(false) {
            return None;
        }
        let frames: Vec<Vec<u8>> = arr(d, "frames")
            .iter()
            .map(|f| f.as_array().map(|v| v.iter().map(|x| x.as_u64().unwrap_or(0) as u8).collect()).unwrap_or_default())
            .collect();
        self.player.feed(rev, &frames);
        self.player.step(w.time, d["fps"].as_f64().unwrap_or(20.0), 1.6);
        if self.player.moving() {
            pace::want(25.0);
        }
        let l = &self.player.level;
        (l.len() >= 4).then(|| [l[0], l[1], l[2], l[3]])
    }
}

fn device_fader(dev: &Value, mic: bool, level: Option<f32>) -> Fader {
    let name = dev["name"].as_str().unwrap_or("?").to_string();
    Fader {
        key: dev["id"].as_str().unwrap_or("").to_string(),
        label: name,
        value: Scale::Percent.position(dev["volume"].as_f64().unwrap_or(0.0)),
        muted: dev["muted"].as_bool().unwrap_or(false),
        peak: Some(level.unwrap_or(dev["peak"].as_f64().unwrap_or(0.0) as f32 / 100.0)),
        scale: Scale::Percent,
        icon_mic: mic,
        action: "audio.volume",
        level_key: "level",
        args: json!({}),
        mute: Some(("audio.mute", json!({}))),
        centre: false,
    }
}

#[derive(Default)]
struct DeviceVolume {
    bank: Bank,
    play: MeterPlay,
}

impl WidgetImpl for DeviceVolume {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = with_title(cx, cx.inner(rect), w);
        self.bank.hits.clear();
        let Some(d) = data_or_note(cx, r, w, "audio-devices", "device volume") else { return };
        let outs = arr(d, "outputs");
        let sel = w.opt_str("device").unwrap_or("");
        let Some(dev) = pick_device(&outs, sel) else {
            return note(cx, r, &format!("Output \"{sel}\" is not present"));
        };
        let live = self.play.levels(w).filter(|_| sel.trim().is_empty() || dev["console"] == json!(true)).map(|l| l[0]);
        let item = device_fader(dev, false, live);
        self.bank.draw(cx, rect, r, w, &[item], vertical_layout(w), meter_vertical(w), true);
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        tap(&self.bank, pos)
    }
}

#[derive(Default)]
struct Balance {
    bank: Bank,
    play: MeterPlay,
}

impl WidgetImpl for Balance {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = with_title(cx, cx.inner(rect), w);
        self.bank.hits.clear();
        let Some(d) = data_or_note(cx, r, w, "audio-devices", "balance") else { return };
        let outs = arr(d, "outputs");
        let sel = w.opt_str("device").unwrap_or("");
        let Some(dev) = pick_device(&outs, sel) else {
            return note(cx, r, &format!("Output \"{sel}\" is not present"));
        };
        let (Some(l), Some(rt)) = (dev["left"].as_f64(), dev["right"].as_f64()) else {
            return note(cx, r, "This device has no separate left and right channels");
        };
        let live = self.play.levels(w).map(|v| v[0]);
        let mk = |key: &str, label: &str, v: f64, other: &str, ov: f64, lk: &'static str| Fader {
            key: key.into(),
            label: label.into(),
            value: Scale::Percent.position(v),
            muted: false,
            peak: live,
            scale: Scale::Percent,
            icon_mic: false,
            action: "audio.balance",
            level_key: lk,
            args: json!({ other: ov }),
            mute: None,
            centre: false,
        };
        let items = [mk("l", "Left", l, "right", rt, "left"), mk("r", "Right", rt, "left", l, "right")];
        self.bank.draw(cx, rect, r, w, &items, false, meter_vertical(w), true);
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        tap(&self.bank, pos)
    }
}

// ------------------------------------------------------------------ microphone

#[derive(Default)]
struct Microphone {
    bank: Bank,
    play: MeterPlay,
    hits: Hits,
    lv: f32,
    last: f64,
}

impl WidgetImpl for Microphone {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = with_title(cx, cx.inner(rect), w);
        self.bank.hits.clear();
        self.hits.clear();
        let Some(d) = data_or_note(cx, r, w, "audio-devices", "microphone") else { return };
        let ins = arr(d, "inputs");
        let sel = w.opt_str("device").unwrap_or("");
        let Some(dev) = pick_device(&ins, sel) else {
            return note(cx, r, &format!("Microphone \"{sel}\" is not present"));
        };
        let live = self.play.levels(w).filter(|_| sel.trim().is_empty() || dev["console"] == json!(true)).map(|l| l[1]);
        let layout = w.opt_str("layout").unwrap_or("classic");
        if layout == "classic" {
            let item = device_fader(dev, true, live);
            return self.bank.draw(cx, rect, r, w, &[item], vertical_layout(w), false, true);
        }
        // big and mute-only layouts: one large mute button with the live level around it
        let muted = dev["muted"].as_bool().unwrap_or(false);
        let dt = (w.time - self.last).clamp(0.0, 0.2) as f32;
        self.last = w.time;
        let target = if muted { 0.0 } else { live.unwrap_or(dev["peak"].as_f64().unwrap_or(0.0) as f32 / 100.0) };
        self.lv = smooth(self.lv, target, dt);
        meter_pace(self.lv, target, 0.0);
        let slider = layout == "big" && r.h > 120.0;
        let area = if slider { Rect::new(r.x, r.y, r.w, r.h - 52.0) } else { r };
        let rad = (area.w.min(area.h) / 2.0 - 8.0).max(18.0);
        let (bx, by) = (area.x + area.w / 2.0, area.y + area.h / 2.0 - 8.0);
        if self.lv > 0.01 {
            crate::ui::shapes::circle(bx, by, rad + 6.0 * self.lv + 2.0, level_color(self.lv).with_alpha(0.35));
        }
        let fill = if muted { color_red() } else { cx.accent() };
        let b = round_button(bx, by, rad, fill);
        mic_icon(bx, by, rad * 1.1, muted, macroquad::prelude::WHITE);
        self.hits.add(b, Action::new("audio.mute"));
        let msg = if muted { "Muted - tap to talk" } else { "Live - tap to mute" };
        text_center(cx, msg, area.x + area.w / 2.0, by + rad + 16.0, 13.0, area.w, Weight::Bold, cx.fg());
        if slider {
            let item = device_fader(dev, true, None);
            let mut it = item;
            it.mute = None;
            it.peak = None;
            it.label = "Gain".into();
            self.bank.draw(cx, rect, Rect::new(r.x, r.bottom() - 46.0, r.w, 46.0), w, &[it], false, false, true);
        }
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        self.hits.at(pos.x, pos.y).or_else(|| tap(&self.bank, pos))
    }
}

fn color_red() -> macroquad::prelude::Color {
    crate::ui::shapes::color([0xd6, 0x3b, 0x2f])
}

trait Alpha {
    fn with_alpha(self, a: f32) -> Self;
}
impl Alpha for macroquad::prelude::Color {
    fn with_alpha(mut self, a: f32) -> Self {
        self.a = a;
        self
    }
}

// ------------------------------------------------------------------ brightness

#[derive(Default)]
struct Brightness {
    bank: Bank,
}

impl WidgetImpl for Brightness {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = control_title(cx, cx.inner(rect), w, "sun", "p.light");
        self.bank.hits.clear();
        let Some(d) = data_or_note(cx, r, w, "audio-brightness", "brightness") else { return };
        let sel = w.opt_str("device").unwrap_or("").trim().to_lowercase();
        let items: Vec<Fader> = arr(d, "monitors")
            .iter()
            .filter(|m| sel.is_empty()
                || m["id"].as_str().unwrap_or("").eq_ignore_ascii_case(&sel)
                || m["name"].as_str().unwrap_or("").to_lowercase().contains(&sel))
            .map(|m| Fader {
                key: m["id"].as_str().unwrap_or("").into(),
                label: if m["id"] == "panel" {
                    if crate::core::i18n::lang() == "ru" { "Ноутбук".into() } else { "Built-in".into() }
                } else {
                    m["name"].as_str().unwrap_or("Monitor").into()
                },
                value: Scale::Percent.position(m["level"].as_f64().unwrap_or(0.0)),
                muted: false,
                peak: None,
                scale: Scale::Percent,
                icon_mic: false,
                action: "brightness.set",
                level_key: "level",
                args: json!({ "monitor": m["id"] }),
                mute: None,
                centre: false,
            })
            .collect();
        if items.is_empty() {
            return note(cx, r, "No monitor answers brightness commands (DDC/CI or laptop panel)");
        }
        self.bank.draw(cx, rect, r, w, &items, vertical_layout(w), false, true);
    }
}

// ------------------------------------------------------------------ equalizer

#[derive(Default)]
struct Equalizer {
    bank: Bank,
}

fn freq_label(f: u64) -> String {
    if f >= 1000 {
        format!("{}k", f / 1000)
    } else {
        f.to_string()
    }
}

impl WidgetImpl for Equalizer {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let mut r = with_title(cx, cx.inner(rect), w);
        self.bank.hits.clear();
        let Some(d) = data_or_note(cx, r, w, "audio-eq", "equalizer") else { return };
        let control = w.opt_bool("control", false);
        let installed = d["installed"] == json!(true);
        let status = if !control {
            "View only: allow changes in the widget settings"
        } else if !installed {
            "Equalizer APO not found: gains are saved but not applied"
        } else if d["writable"] != json!(true) {
            "Equalizer APO's config is read only: run the agent as administrator"
        } else {
            "Equalizer APO active (add: Include: rustbox-eq.txt)"
        };
        text_left(cx, status, r.x, r.bottom() - 6.0, 11.0, r.w - 56.0, Weight::Regular, cx.muted());
        if control {
            let b = Rect::new(r.right() - 52.0, r.bottom() - 18.0, 52.0, 18.0);
            text_right(cx, "Reset", b.x, b.y + 9.0, 12.0, b.w, Weight::Bold, cx.accent());
            self.bank.hits.add(Rect::new(b.x - 8.0, b.y - 8.0, b.w + 8.0, b.h + 12.0), Action::new("audio.eq.reset"));
        }
        r.h = (r.h - 24.0).max(0.0);
        let freqs = arr(d, "freqs");
        let gains = arr(d, "gains");
        let items: Vec<Fader> = (0..10)
            .map(|i| Fader {
                key: i.to_string(),
                label: freq_label(freqs.get(i).and_then(Value::as_u64).unwrap_or(0)),
                value: Scale::Db.position(gains.get(i).and_then(Value::as_f64).unwrap_or(0.0)),
                muted: false,
                peak: None,
                scale: Scale::Db,
                icon_mic: false,
                action: "audio.eq",
                level_key: "gain",
                args: json!({ "band": i }),
                mute: None,
                centre: true,
            })
            .collect();
        self.bank.draw(cx, rect, r, w, &items, true, false, control);
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        tap(&self.bank, pos)
    }
}
