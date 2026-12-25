//! `dictate`: a draft text edited with the on-screen keyboard, sent to be typed on the PC, plus a
//! row of editing keys. (The phone's speech recognizer is not available in this build.)

use macroquad::prelude::*;
use serde_json::json;

use super::common::*;
use crate::core::layout::Rect;
use crate::ui::shapes::rounded_rect;
use crate::ui::text::Weight;
use crate::widgets::weather_personal::textinput;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("dictate", || Box::new(Dictate::default()));
}

const MAX_CHARS: usize = 1000;
const KEYS: [(&str, &str); 8] = [("Ent", "enter"), ("Bks", "backspace"), ("Esc", "esc"), ("Tab", "tab"), ("<", "left"), ("^", "up"), ("v", "down"), (">", "right")];

#[derive(Default)]
struct Dictate {
    hits: Hits,
}

fn draft(w: &WidgetView) -> String {
    w.data.and_then(|d| d.data["draft"].as_str().map(String::from)).unwrap_or_default()
}

impl WidgetImpl for Dictate {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let r = cx.inner(rect);
        let control = w.opt_bool("control", false);
        let keys = w.opt_bool("keys", false);
        let key_h = if keys && r.h > 90.0 { 28.0 } else { 0.0 };
        let btn_h = 34.0;
        let area = Rect::new(r.x, r.y, r.w, (r.h - btn_h - key_h - 12.0).max(24.0));
        rounded_rect(area, 10.0, cx.track());
        let text = draft(w);
        let pad = area.inset(8.0);
        if text.is_empty() {
            text_mid(cx, "Tap to write", pad.x, pad.y + 9.0, 14.0, pad.w, Weight::Regular, cx.muted());
        } else {
            let size = 14.0;
            let lines = cx.fonts.wrap(&text, size, pad.w, Weight::Regular);
            let max = ((pad.h / (size * 1.3)) as usize).max(1);
            let skip = lines.len().saturating_sub(max);
            for (i, l) in lines.iter().skip(skip).take(max).enumerate() {
                cx.fonts.draw(l, pad.x, pad.y + size + i as f32 * size * 1.3, size, Weight::Regular, cx.fg());
            }
        }
        self.hits.add(area, Tap::Local("edit", 0));
        let by = area.bottom() + 6.0;
        let clear_w = (r.w * 0.3 - 3.0).max(btn_h);
        let send = Rect::new(r.x, by, r.w - clear_w - 6.0, btn_h);
        let clear = Rect::new(r.right() - clear_w, by, clear_w, btn_h);
        let fits = cx.fonts.width("Clear", 10.0, Weight::Bold) <= clear.w - 6.0;
        button(cx, send, if control { "Type on PC" } else { "Typing is off" }, control && !text.is_empty(), control);
        button(cx, clear, if fits { "Clear" } else { "×" }, false, true);
        self.hits.add(send, Tap::Local("send", 0));
        self.hits.add(clear, Tap::Local("clear", 0));
        if key_h > 0.0 {
            let ky = by + btn_h + 6.0;
            let kw = (r.w - 3.0 * 7.0) / 8.0;
            for (i, (label, _)) in KEYS.iter().enumerate() {
                let b = Rect::new(r.x + i as f32 * (kw + 3.0), ky, kw, key_h);
                button(cx, b, label, false, control);
                self.hits.add(b, Tap::Local("key", i));
            }
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let tap = self.hits.at(pos.x, pos.y)?.clone();
        let w = cx.view;
        let control = w.opt_bool("control", false);
        match tap {
            Tap::Local("edit", _) => {
                textinput::open(textinput::Request {
                    page: w.page.to_string(),
                    widget: w.widget.id.clone(),
                    title: "Dictation".into(),
                    text: draft(w),
                    multiline: false,
                    max_len: MAX_CHARS,
                    finish: Box::new(|t| json!({ "draft": t })),
                });
                None
            }
            Tap::Local("clear", _) => {
                cx.put_data(json!({ "draft": "" }));
                None
            }
            Tap::Local("send", _) => {
                if !control {
                    cx.toast("Turn on \"Type the text on the computer\" in the widget settings");
                    return None;
                }
                let text = draft(w);
                if text.trim().is_empty() {
                    cx.toast("Write something first");
                    return None;
                }
                cx.put_data(json!({ "draft": "" }));
                Some(Action::with_args("dictate.type", json!({ "text": text })))
            }
            Tap::Local("key", i) => {
                if !control {
                    cx.toast("Typing is off in the widget settings");
                    return None;
                }
                Some(Action::with_args("dictate.key", json!({ "key": KEYS[i].1, "mods": "" })))
            }
            _ => None,
        }
    }
}
