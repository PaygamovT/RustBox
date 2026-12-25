//! `phone-audio`: the phone as the PC's speaker and microphone. The switches live in
//! [`crate::core::voice`], so the call goes on when another page is shown.

use std::sync::Mutex;

use macroquad::prelude::{Color, Vec2};
use rustbox_protocol::voice::flag;
use rustbox_protocol::Config;

use super::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};
use crate::core::layout::Rect;
use crate::core::i18n::{lang, t};
use crate::core::voice::{voice, Voice};
use crate::ui::pace;
use crate::ui::icons;
use crate::ui::shapes::rounded_rect;
use crate::ui::text::{Align, Weight};

pub const KIND: &str = "phone-audio";
const RED: Color = Color::new(0.90, 0.24, 0.24, 1.0);
const GAP: f32 = 6.0;
const AMBER: u32 = 0xfbbf24;

/// The problem last shown as a toast: small tiles have no room for text, and several of them share
/// one call.
static TOLD: Mutex<String> = Mutex::new(String::new());

pub fn register(reg: &mut WidgetRegistry) {
    reg.register(KIND, || Box::new(PhoneAudio::default()));
    // the same switch without the microphone
    reg.register("pc-listen", || Box::new(PhoneAudio::default()));
}

/// Switches to turn on when the panel starts (`autoSpeaker` / `autoMic` of any such widget).
pub fn auto_flags(config: &Config) -> u8 {
    let on = |key: &str| {
        config
            .pages
            .iter()
            .flat_map(|p| &p.widgets)
            .any(|w| w.kind == KIND && w.options.get(key).and_then(|v| v.as_bool()) == Some(true))
    };
    (if on("autoSpeaker") { flag::SPEAKER } else { 0 }) | (if on("autoMic") { flag::MIC } else { 0 })
}

/// Which switches a widget has: `(speaker, microphone)`.
fn buttons(kind: &str, option: Option<&str>) -> (bool, bool) {
    match (kind, option) {
        (KIND, Some("mic")) => (false, true),
        (KIND, Some("speaker")) => (true, false),
        (KIND, _) => (true, true),
        _ => (true, false),
    }
}

/// Is the tile too small for anything but the buttons themselves?
fn is_tiny(r: Rect) -> bool {
    r.w.min(r.h) < 72.0
}

/// Room for one button or two: side by side, or one above the other in a tall tile.
fn places(r: Rect, two: bool) -> (Rect, Option<Rect>) {
    if !two {
        return (r, None);
    }
    if r.h > r.w {
        let h = (r.h - GAP) / 2.0;
        return (Rect::new(r.x, r.y, r.w, h), Some(Rect::new(r.x, r.y + h + GAP, r.w, h)));
    }
    let w = (r.w - GAP) / 2.0;
    (Rect::new(r.x, r.y, w, r.h), Some(Rect::new(r.x + w + GAP, r.y, w, r.h)))
}

#[derive(Default)]
struct PhoneAudio {
    hits: Vec<(Rect, u8)>,
    levels: [f32; 2],
    last: f64,
}

/// One line about the state of the call: text and whether it is a problem.
fn status(v: &Voice) -> (String, bool) {
    let ru = lang() == "ru";
    let remote = v.remote();
    let error = Some(v.error()).filter(|e| !e.is_empty()).or(remote.error);
    if let Some(e) = error {
        return (e, true);
    }
    if !v.wanted() {
        return (if ru {"Нажмите, чтобы включить"} else {"Tap to switch on"}.into(), false);
    }
    if !v.is_connected() {
        return (if ru {"Подключение к ПК…"} else {"Connecting to the PC..."}.into(), false);
    }
    if let Some(name) = remote.recording {
        return (if ru {format!("Запись в {name}")} else {format!("Recording to {name}")}, false);
    }
    let delay = if v.has(flag::SPEAKER) {
        if ru {format!("Задержка около {} мс", v.delay_ms())} else {format!("Delay about {} ms", v.delay_ms())}
    } else if ru {"Подключено".into()} else {"Connected".into()};
    if v.has(flag::MIC) {
        let to = if remote.cable {
            if lang() == "ru" {"Микрофон на ПК — CABLE Output"} else {"apps on the PC hear you as CABLE Output"}
        } else if v.has(flag::MONITOR) {
            if lang() == "ru" {"Голос слышен в динамиках ПК"} else {"you are heard on the PC's speakers"}
        } else {
            if lang() == "ru" {"Голос передаётся на ПК"} else {"the PC receives your voice"}
        };
        return (format!("{delay} · {to}"), false);
    }
    (delay, false)
}

impl PhoneAudio {
    #[allow(clippy::too_many_arguments)]
    fn big(&mut self, cx: &DrawCtx, r: Rect, icon: &str, label: &str, bit: u8, on_col: Color, level: f32) {
        let on = voice().has(bit);
        let fill = icons::tile_fill(crate::ui::shapes::color(cx.pal.card()), on_col, if on { 0.58 } else { 0.075 });
        let side = r.h >= 54.0;
        rounded_rect(r, if side { (r.h * 0.16).min(16.0) } else { (cx.radius - 2.0).clamp(6.0, r.h / 2.0) }, fill);
        let white = Color::new(1.0, 1.0, 1.0, 1.0);
        let col = if on { white } else { on_col };
        if r.w > 110.0 && r.h > 95.0 {
            let rail = Rect::new(r.right() - 47.0, r.y + 13.0, 34.0, 19.0);
            rounded_rect(rail, 9.5, if on {white} else {cx.track()});
            crate::ui::shapes::circle(rail.x + if on {24.5} else {9.5}, rail.y + 9.5, 6.7, if on {on_col} else {cx.muted()});
        }
        let size = (r.h.min(r.w) * if side { 0.4 } else { 0.56 }).clamp(16.0, 52.0);
        let mid = r.x + r.w / 2.0;
        icons::draw(icon, mid, r.y + r.h * if side { 0.41 } else { 0.5 }, size, col);
        if side {
            let ts = cx.fonts.fit_size(label, (r.h * 0.15).clamp(12.0, 17.0), r.w - 10.0, Weight::Bold);
            cx.fonts.draw_aligned(label, r.x + 5.0, r.y + r.h * 0.70, r.w - 10.0, ts, Align::Center, Weight::Bold, if on { white } else { cx.fg() });
        }
        if on {
            let bar = Rect::new(r.x + 12.0, r.bottom() - 10.0, r.w - 24.0, 4.0);
            rounded_rect(bar, 2.0, Color::new(1.0, 1.0, 1.0, 0.25));
            if level > 0.01 {
                rounded_rect(Rect::new(bar.x, bar.y, (bar.w * level).max(4.0), bar.h), 2.0, white);
            }
        }
        self.hits.push((r, bit));
    }

    fn small(&mut self, cx: &DrawCtx, r: Rect, icon: &str, label: &str, bit: u8) {
        let on = voice().has(bit);
        let tint = icons::tint(icon).unwrap_or(cx.accent());
        rounded_rect(r, 10.0, if on { icons::tile_fill(cx.track(), tint, 0.55) } else { cx.track() });
        let isz = (r.h * 0.5).min(18.0);
        let mut x = r.x + 8.0;
        icons::draw(icon, x + isz / 2.0, r.y + r.h / 2.0, isz, if on { cx.fg() } else { tint });
        x += isz + 6.0;
        let room = r.right() - x - 4.0;
        let ts = cx.fonts.fit_size(label, 13.0, room, Weight::Bold).max(9.0);
        cx.fonts.draw_aligned(label, x, r.y + r.h / 2.0 + ts * 0.35, room, ts, Align::Left, Weight::Bold, cx.fg());
        self.hits.push((r, bit));
    }
}

/// Meter scale: speech peaks sit low on a linear bar.
fn loud(peak: f32) -> f32 {
    peak.clamp(0.0, 1.0).sqrt()
}

impl WidgetImpl for PhoneAudio {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let v = voice();
        if v.wanted() {
            pace::want(20.0);
        }
        let tiny = is_tiny(rect);
        let (has_speaker, has_mic) = buttons(&w.widget.kind, w.opt_str("buttons"));
        // a small tile with one button is the button
        let mut r = match (tiny, has_speaker && has_mic) {
            (true, true) => rect.inset(4.0),
            (true, false) => rect.inset(1.0),
            _ => cx.inner(rect),
        };
        self.hits.clear();
        let fall = ((w.time - self.last).clamp(0.0, 0.2) * 2.5) as f32;
        self.last = w.time;
        for (shown, now) in self.levels.iter_mut().zip([v.speaker_level(), v.mic_level()]) {
            *shown = loud(now).max(*shown - fall);
        }
        let title = w.opt_str("title").unwrap_or("").trim();
        if !title.is_empty() && r.h >= 110.0 {
            cx.fonts.draw_aligned(title, r.x, r.y + 12.0, r.w, 14.0, Align::Left, Weight::Bold, cx.muted());
            r = Rect::new(r.x, r.y + 22.0, r.w, r.h - 22.0);
        }
        let (text, bad) = status(v);
        if tiny {
            let mut told = TOLD.lock().unwrap();
            if bad && *told != text {
                cx.toast(text.clone());
                *told = text;
            } else if !bad {
                told.clear();
            }
        } else if r.h >= 80.0 {
            let col = if bad { Color::from_hex(AMBER) } else { cx.muted() };
            let ts = cx.fonts.fit_size(&text, 12.0, r.w, Weight::Regular).max(10.0);
            cx.fonts.draw_aligned(&text, r.x, r.bottom() - 2.0, r.w, ts, Align::Center, Weight::Regular, col);
            r.h -= 20.0;
        }
        let extras: Vec<(&str, &str, u8)> = [
            ("screen", if lang() == "ru" {"Заглушить ПК"} else {"Mute PC"}, flag::QUIET_PC, flag::SPEAKER),
            ("headphones", if lang() == "ru" {"Слушать на ПК"} else {"Hear on PC"}, flag::MONITOR, flag::MIC),
            ("record", if lang() == "ru" {"Запись"} else {"Record"}, flag::RECORD, flag::MIC),
        ]
        .into_iter()
        .filter(|e| v.has(e.3) && if e.3 == flag::MIC { has_mic } else { has_speaker })
        .map(|e| (e.0, e.1, e.2))
        .collect();
        if !extras.is_empty() && r.h >= 104.0 {
            let h = (r.h * 0.26).clamp(30.0, 44.0);
            let cw = (r.w - GAP * (extras.len() as f32 - 1.0)) / extras.len() as f32;
            for (i, (icon, label, bit)) in extras.into_iter().enumerate() {
                self.small(cx, Rect::new(r.x + i as f32 * (cw + GAP), r.bottom() - h, cw, h), icon, label, bit);
            }
            r.h -= h + GAP;
        }
        let (first, second) = places(r, has_speaker && has_mic);
        let teal = icons::tint("volume").unwrap_or(cx.accent());
        let [speaker, mic] = self.levels;
        if has_speaker {
            self.big(cx, first, "volume", t("p.speaker"), flag::SPEAKER, teal, speaker);
        }
        if has_mic {
            let icon = if v.has(flag::MIC) { "mic" } else { "mic-off" };
            self.big(cx, second.unwrap_or(first), icon, t("p.mic"), flag::MIC, RED, mic);
        }
        // without the line of text a dot says that a switched-on button does not work (yet)
        if tiny && (bad || (v.wanted() && !v.is_connected())) {
            for (r, bit) in &self.hits {
                if v.has(*bit) {
                    crate::ui::shapes::circle(r.right() - 8.0, r.y + 8.0, 3.5, Color::from_hex(AMBER));
                }
            }
        }
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        if let Some((_, bit)) = self.hits.iter().find(|(r, _)| r.contains(pos.x, pos.y)) {
            voice().toggle(*bit);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustbox_protocol::{Page, Widget};
    use serde_json::json;

    #[test]
    fn small_tiles_hold_one_button_or_two() {
        assert_eq!(buttons(KIND, None), (true, true));
        assert_eq!(buttons(KIND, Some("mic")), (false, true));
        assert_eq!(buttons(KIND, Some("speaker")), (true, false));
        assert_eq!(buttons("pc-listen", None), (true, false));
        // 1x1, 2x1 and 1x2 cells of a phone, and the usual 4x2
        let (one, wide, tall) = (Rect::new(0.0, 0.0, 61.0, 52.0), Rect::new(0.0, 0.0, 128.0, 52.0), Rect::new(0.0, 0.0, 61.0, 110.0));
        assert!(is_tiny(one) && is_tiny(wide) && is_tiny(tall) && !is_tiny(Rect::new(0.0, 0.0, 262.0, 110.0)));
        assert_eq!(places(one, false), (one, None));
        let (a, b) = places(wide, true);
        assert!(a.right() < b.unwrap().x && a.h == wide.h);
        let (a, b) = places(tall, true);
        assert!(a.bottom() < b.unwrap().y && a.w == tall.w);
    }

    #[test]
    fn auto_start_reads_the_options() {
        let mut c = Config::default();
        assert_eq!(auto_flags(&c), 0, "nothing listens unless asked");
        let options = json!({ "autoSpeaker": true, "autoMic": false }).as_object().cloned().unwrap();
        c.pages = vec![Page { widgets: vec![Widget { kind: KIND.into(), options, ..Widget::default() }], ..Page::default() }];
        assert_eq!(auto_flags(&c), flag::SPEAKER);
    }
}
