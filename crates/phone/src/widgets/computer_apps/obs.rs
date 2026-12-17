//! `obs`: live / recording state, scene buttons and the record, stream and mic controls.

use macroquad::prelude::*;
use serde_json::json;

use super::common::*;
use super::logic::fmt_hms;
use crate::core::layout::Rect;
use crate::ui::shapes::rounded_rect;
use crate::ui::text::Weight;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("obs", || Box::new(Obs::default()));
}

#[derive(Default)]
struct Obs {
    hits: Hits,
}

fn op(op: &str) -> Action {
    Action::with_args("obs.control", json!({ "op": op }))
}

impl WidgetImpl for Obs {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let r = cx.inner(rect);
        let Some(d) = feed_data(w, "obs") else {
            return message(cx, r, &feed_error(w).unwrap_or_else(|| "Waiting for the PC...".into()));
        };
        if d["connected"] != true {
            return message(cx, r, d["error"].as_str().unwrap_or("OBS is not connected"));
        }
        let control = w.opt_bool("control", true);
        let (live, rec, paused) = (d["streaming"] == true, d["recording"] == true, d["paused"] == true);
        let mut y = r.y;
        // state chips with timers
        let chip_w = (r.w - 8.0) / 2.0;
        for (i, (label, on, ms, col)) in [("LIVE", live, &d["stream_ms"], C_RED), ("REC", rec, &d["record_ms"], if paused { C_AMBER } else { C_RED })].iter().enumerate() {
            let c = Rect::new(r.x + i as f32 * (chip_w + 8.0), y, chip_w, 34.0);
            rounded_rect(c, 8.0, if *on { *col } else { cx.track() });
            let fg = if *on { C_WHITE } else { cx.muted() };
            text_mid(cx, label, c.x + 10.0, c.y + 17.0, 13.0, 50.0, Weight::Bold, fg);
            let t = if *on { fmt_hms(ms.as_u64().unwrap_or(0)) } else { "off".into() };
            text_right(cx, &t, c.right() - 8.0, c.y + 17.0, 15.0, c.w - 56.0, Weight::Bold, fg);
        }
        y += 40.0;
        if let Some(scene) = d["scene"].as_str() {
            text_mid(cx, &format!("Scene: {scene}"), r.x, y + 9.0, 13.0, r.w, Weight::Regular, cx.muted());
        }
        y += 22.0;
        if control && y + 36.0 <= r.bottom() {
            let mic = &d["mic"];
            let n = if mic.is_object() { 4 } else { 3 };
            let bw = (r.w - 6.0 * (n as f32 - 1.0)) / n as f32;
            let items: Vec<(&str, &str, bool)> = {
                let mut v = vec![("Record", "record", rec && !paused), ("Pause", "pause", paused), ("Stream", "stream", live)];
                if mic.is_object() {
                    v.push(("Mic", "mic", mic["muted"] == true));
                }
                v
            };
            for (i, (label, o, on)) in items.iter().enumerate() {
                let b = Rect::new(r.x + i as f32 * (bw + 6.0), y, bw, 34.0);
                let label = if *o == "mic" && *on { "Muted" } else { label };
                button(cx, b, label, *on, true);
                self.hits.add(b, Tap::Act(op(o)));
            }
            y += 40.0;
        }
        if w.opt_bool("scenes", true) {
            let scenes = d["scenes"].as_array().cloned().unwrap_or_default();
            let cols = if r.w > 260.0 { 2 } else { 1 };
            let bw = (r.w - 6.0 * (cols as f32 - 1.0)) / cols as f32;
            for (i, s) in scenes.iter().enumerate() {
                let (row, col) = (i / cols, i % cols);
                let b = Rect::new(r.x + col as f32 * (bw + 6.0), y + row as f32 * 36.0, bw, 32.0);
                if b.bottom() > r.bottom() + 0.5 {
                    break;
                }
                let name = s.as_str().unwrap_or("");
                button(cx, b, name, d["scene"] == *s, control);
                if control {
                    self.hits.add(b, Tap::Act(Action::with_args("obs.control", json!({ "op": "scene", "scene": name }))));
                }
            }
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        match self.hits.at(pos.x, pos.y)? {
            Tap::Act(a) => {
                if !cx.view.opt_bool("control", true) {
                    cx.toast("Control is off in the widget settings");
                    return None;
                }
                Some(a.clone())
            }
            Tap::Local(..) => None,
        }
    }
}
