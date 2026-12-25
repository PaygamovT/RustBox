//! `shortcuts`, `button`, `trackpad`, `clipboard`, `command` and `app-console`.

use macroquad::prelude::*;
use crate::ui::screen::{mouse_position};
use serde_json::{json, Value};

use super::capture;
use super::draw::*;
use super::model::*;
use crate::core::layout::Rect;
use crate::ui::shapes::{color, ring, rounded_rect};
use crate::ui::text::Weight;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("shortcuts", || Box::new(Shortcuts));
    reg.register("button", || Box::new(BigButton));
    reg.register("trackpad", || Box::new(Trackpad::default()));
    reg.register("clipboard", || Box::new(Clipboard));
    reg.register("command", || Box::new(Command));
    reg.register("app-console", || Box::new(Console));
    reg.register("numpad", || Box::new(Numpad));
}

struct Numpad;

const KEYPAD: [(&str, &str, u8, u8, u8, u8); 17] = [
    ("numlock", "Num", 0, 0, 1, 1), ("divide", "/", 1, 0, 1, 1),
    ("multiply", "×", 2, 0, 1, 1), ("subtract", "−", 3, 0, 1, 1),
    ("7", "7", 0, 1, 1, 1), ("8", "8", 1, 1, 1, 1),
    ("9", "9", 2, 1, 1, 1), ("add", "+", 3, 1, 1, 2),
    ("4", "4", 0, 2, 1, 1), ("5", "5", 1, 2, 1, 1), ("6", "6", 2, 2, 1, 1),
    ("1", "1", 0, 3, 1, 1), ("2", "2", 1, 3, 1, 1), ("3", "3", 2, 3, 1, 1),
    ("enter", "Enter", 3, 3, 1, 2), ("0", "0", 0, 4, 2, 1), ("decimal", ".", 2, 4, 1, 1),
];

fn keypad_rects(rect: Rect, control: bool) -> impl Iterator<Item = (&'static str, &'static str, Rect)> {
    let mut r = inner(rect);
    if !control { r.h *= 0.8; }
    let gap = (r.w.min(r.h) * 0.025).clamp(2.0, 6.0);
    let cw = (r.w + gap) / 4.0;
    let ch = (r.h + gap) / 5.0;
    KEYPAD.into_iter().map(move |(id, label, x, y, w, h)| {
        (id, label, Rect::new(r.x + cw * f32::from(x), r.y + ch * f32::from(y), cw * f32::from(w) - gap, ch * f32::from(h) - gap))
    })
}

impl WidgetImpl for Numpad {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let control = w.opt_bool("control", false);
        for (id, label, r) in keypad_rects(rect, control) {
            let tint = if id.len() == 1 { cx.track() } else { crate::ui::shapes::with_alpha(w.pal.accent, 0.18) };
            rounded_rect(r, (r.h * 0.22).min(10.0), tint);
            let size = (r.h.min(r.w) * 0.46).clamp(9.0, 26.0);
            let size = cx.fonts.fit_size(label, size, r.w - 4.0, Weight::Bold);
            text_center(cx, label, r.x + r.w / 2.0, r.y + r.h / 2.0, size, r.w - 3.0, Weight::Bold, if control { cx.fg() } else { cx.muted() });
        }
        if !control {
            let r = inner(rect);
            text_center(cx, "Keypad control is off", r.x + r.w / 2.0, r.y + r.h * 0.92, 12.0, r.w, Weight::Regular, cx.muted());
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        if !cx.view.opt_bool("control", false) { return None; }
        let (key, _, _) = keypad_rects(rect, true).find(|(_, _, r)| r.contains(pos.x, pos.y))?;
        Some(Action::with_args("numpad.key", json!({"key": key})))
    }
}

fn inner(rect: Rect) -> Rect {
    let pad = (rect.h.min(rect.w) * 0.1).clamp(5.0, 14.0);
    Rect::new(rect.x + pad, rect.y + pad, rect.w - 2.0 * pad, rect.h - 2.0 * pad)
}

fn lines(w: &WidgetView, key: &str) -> Vec<String> {
    w.widget
        .options
        .get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn msg(cx: &DrawCtx, r: Rect, text: &str) {
    crate::ui::empty::draw(cx, r, text);
}

/// A key cap: tinted tile, icon (given, guessed from the text, or the first letter) and label.
fn key_cap(cx: &DrawCtx, r: Rect, icon: &str, label: &str, action: &str, show_label: bool) {
    use crate::ui::icons;
    let guessed = if icon.is_empty() { icons::guess(label, action) } else { icons::from_glyph(icon) };
    let tint = guessed.and_then(icons::tint).unwrap_or_else(|| icons::hashed_tint(label));
    rounded_rect(r, (r.h * 0.2).min(16.0), icons::tile_fill(cx.track(), tint, 0.2));
    let show_label = show_label && !label.is_empty();
    // a low tile has room for one of the two only
    let show_icon = r.h >= 44.0 || !show_label;
    if show_icon {
        let isz = (r.h * 0.4).clamp(16.0, 44.0).min(r.w * 0.6);
        let cy = if show_label { r.y + r.h * 0.38 } else { r.y + r.h / 2.0 };
        let mid = r.x + r.w / 2.0;
        match guessed {
            Some(name) => {
                icons::draw(name, mid, cy, isz, tint);
            }
            None if icon.is_empty() => icons::monogram(cx.fonts, label, mid, cy, isz, tint),
            None => cx.fonts.draw_icon(icon, mid, cy, isz, tint),
        }
    }
    if show_label {
        let size = (r.h * 0.19).clamp(11.0, 17.0);
        let mid = if show_icon { r.y + r.h * 0.8 } else { r.y + r.h / 2.0 };
        let size = cx.fonts.fit_size(label, size, r.w - 8.0, Weight::Bold).max(9.0);
        text_center(cx, label, r.x + r.w / 2.0, mid, size, r.w - 6.0, Weight::Bold, cx.fg());
    }
}

/// `n` cells in `cols` columns inside `r`.
fn grid(r: Rect, n: usize, cols: usize) -> Vec<Rect> {
    if n == 0 {
        return Vec::new();
    }
    let cols = cols.clamp(1, n.max(1));
    let rows = n.div_ceil(cols);
    let gap = 6.0;
    let cw = (r.w - gap * (cols as f32 - 1.0)) / cols as f32;
    let ch = ((r.h - gap * (rows as f32 - 1.0)) / rows as f32).min(cw * 1.8).max(10.0);
    (0..n)
        .map(|i| Rect::new(r.x + (i % cols) as f32 * (cw + gap), r.y + (i / cols) as f32 * (ch + gap), cw, ch))
        .collect()
}

// ------------------------------------------------------------------ shortcuts, button

struct Shortcuts;

fn item_rects(rect: Rect, w: &WidgetView) -> (Vec<(String, String, String)>, Vec<Rect>) {
    let items = parse_items(&lines(w, "items"));
    let cols = w.opt_f64("columns", 4.0) as usize;
    let rects = grid(inner(rect), items.len(), cols);
    (items, rects)
}

impl WidgetImpl for Shortcuts {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let (items, rects) = item_rects(rect, w);
        if items.is_empty() {
            return msg(cx, inner(rect), "No shortcuts yet: add lines like  Mute | keys:ctrl+shift+m  in the widget settings");
        }
        for ((label, icon, action), r) in items.iter().zip(&rects) {
            key_cap(cx, *r, icon, label, action, true);
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        let (_, rects) = item_rects(rect, cx.view);
        let i = rects.iter().position(|r| r.contains(pos.x, pos.y))?;
        Some(Action::with_args("shortcut.run", json!({ "index": i })))
    }
}

struct BigButton;

impl WidgetImpl for BigButton {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = inner(rect);
        if w.opt_str("action").unwrap_or("").is_empty() {
            return msg(cx, r, "Set an action in the widget settings");
        }
        key_cap(cx, r, w.opt_str("icon").unwrap_or(""), w.opt_str("label").unwrap_or(""), w.opt_str("action").unwrap_or(""), w.opt_bool("showLabel", true));
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, _pos: Vec2) -> Option<Action> {
        if cx.view.opt_str("action").unwrap_or("").is_empty() {
            cx.toast("This button has no action yet");
            return None;
        }
        Some(Action::new("shortcut.run"))
    }
}

// ------------------------------------------------------------------ trackpad

#[derive(Default)]
struct Trackpad {
    pad: Pad,
    flash: f64,
}

fn bar_rect(r: Rect, w: &WidgetView) -> Option<Rect> {
    let bw = w.opt_f64("scrollBarWidth", 36.0) as f32;
    match w.opt_str("scrollBar").unwrap_or("right") {
        "left" => Some(Rect::new(r.x, r.y, bw, r.h)),
        "none" => None,
        _ => Some(Rect::new(r.right() - bw, r.y, bw, r.h)),
    }
}

impl WidgetImpl for Trackpad {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = inner(rect);
        let control = w.opt_bool("control", false);
        rounded_rect(r, 14.0, cx.track());
        let bar = bar_rect(r, w);
        if let Some(b) = bar {
            rounded_rect(b, (b.w / 2.0).min(12.0), crate::ui::shapes::with_alpha(w.pal.fg, 0.08));
            for i in 0..3 {
                let y = b.y + b.h / 2.0 + (i as f32 - 1.0) * 14.0;
                crate::ui::shapes::line(b.x + b.w * 0.3, y, b.x + b.w * 0.7, y, 2.0, cx.muted());
            }
        }
        let pad_area = match bar {
            Some(b) if b.x > r.x + 1.0 => Rect::new(r.x, r.y, r.w - b.w, r.h),
            Some(b) => Rect::new(r.x + b.w, r.y, r.w - b.w, r.h),
            None => r,
        };
        if !control {
            return msg(cx, pad_area.inset(4.0), "Mouse control is off. Enable it in the widget settings.");
        }
        let hint = if self.pad.touching { "" } else { "Drag to move, tap to click, hold to drag" };
        text_center(cx, hint, pad_area.x + pad_area.w / 2.0, pad_area.y + pad_area.h / 2.0, 14.0, pad_area.w - 10.0, Weight::Regular, cx.muted());
        self.drive(r, rect, bar, w);
        // right-click with the right mouse button (desktop preview)
        let (mx, my) = mouse_position();
        if is_mouse_button_pressed(MouseButton::Right) && r.contains(mx, my) {
            capture::push(w.page, &w.widget.id, "input.mouse", json!({ "op": "click", "button": "right" }));
        }
    }
}

impl Trackpad {
    fn drive(&mut self, r: Rect, outer: Rect, bar: Option<Rect>, w: &WidgetView) {
        let (mx, my) = mouse_position();
        let t = get_time();
        let cfg = PadCfg {
            sens: w.opt_f64("sensitivity", 1.0) as f32,
            accel: w.opt_bool("acceleration", true),
            hold_s: w.opt_f64("holdDuration", 350.0) / 1000.0,
            scroll: w.opt_f64("scrollSpeed", 1.0) as f32,
            natural: w.opt_bool("naturalScroll", false),
            double_tap_drag: w.opt_bool("doubleTapDrag", false),
        };
        if !self.pad.touching && pressed_in(r, outer) {
            capture::begin();
            let in_bar = bar.is_some_and(|b| b.contains(mx, my));
            self.pad.down((mx, my), t, in_bar);
        }
        if !self.pad.touching {
            return;
        }
        let fingers = touches().len().max(1) as u32;
        let mut ev = self.pad.update((mx, my), fingers, t, &cfg);
        if !is_mouse_button_down(MouseButton::Left) {
            ev.extend(self.pad.up(t, &cfg));
            capture::end();
        }
        for e in ev {
            let (op, args) = match e {
                PadEvent::Move(dx, dy) => ("move", json!({ "op": "move", "dx": dx, "dy": dy })),
                PadEvent::Scroll(dy) => ("scroll", json!({ "op": "scroll", "dy": dy })),
                PadEvent::Click(b) => ("click", json!({ "op": "click", "button": b })),
                PadEvent::Down => ("down", json!({ "op": "down" })),
                PadEvent::Up => ("up", json!({ "op": "up" })),
            };
            let _ = op;
            capture::push(w.page, &w.widget.id, "input.mouse", args);
        }
        self.flash = t;
    }
}

// ------------------------------------------------------------------ clipboard

struct Clipboard;

fn clip_rows(r: Rect, n: usize, has_title: bool) -> Vec<Rect> {
    let top = r.y + if has_title { 26.0 } else { 0.0 };
    let rh = 32.0;
    (0..n)
        .map(|i| Rect::new(r.x, top + i as f32 * (rh + 4.0), r.w, rh))
        .filter(|row| row.bottom() <= r.bottom() + 1.0)
        .collect()
}

impl WidgetImpl for Clipboard {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = inner(rect);
        let title = w.opt_str("title").unwrap_or("Clipboard");
        if !title.is_empty() {
            text_mid(cx, title, r.x, r.y + 9.0, 14.0, r.w, Weight::Bold, cx.fg());
        }
        let top = if title.is_empty() { 0.0 } else { 26.0 };
        let area = Rect::new(r.x, r.y + top, r.w, (r.h - top).max(20.0));
        if !w.opt_bool("record", false) {
            return msg(cx, area, "Recording is off. Turn it on in the widget settings to see what is copied on the PC.");
        }
        let Some((d, _)) = feed_prefixed(w, "clipboard:") else {
            return msg(cx, area, "waiting for the PC...");
        };
        if d["supported"] == json!(false) {
            return msg(cx, area, "Clipboard history: Windows only");
        }
        let items: Vec<&str> = d["items"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        if items.is_empty() {
            return msg(cx, area, "Nothing copied yet");
        }
        for (row, text) in clip_rows(r, items.len(), !title.is_empty()).iter().zip(&items) {
            rounded_rect(*row, 8.0, cx.track());
            let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
            text_mid(cx, &one, row.x + 8.0, row.y + row.h / 2.0, 14.0, row.w - 16.0, Weight::Regular, cx.fg());
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        let w = cx.view;
        if !w.opt_bool("record", false) {
            return None;
        }
        let n = feed_prefixed(w, "clipboard:").and_then(|(d, _)| d["items"].as_array().map(Vec::len)).unwrap_or(0);
        let has_title = !w.opt_str("title").unwrap_or("Clipboard").is_empty();
        let i = clip_rows(inner(rect), n, has_title).iter().position(|r| r.contains(pos.x, pos.y))?;
        cx.toast("Copied");
        Some(Action::with_args("clipboard.copy", json!({ "index": i })))
    }
}

// ------------------------------------------------------------------ command

struct Command;

impl WidgetImpl for Command {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = inner(rect);
        let title = w.opt_str("title").unwrap_or("Command");
        let mut y = r.y;
        if !title.is_empty() {
            text_mid(cx, title, r.x, r.y + 8.0, 13.0, r.w, Weight::Bold, cx.muted());
            y += 20.0;
        }
        let Some((d, _)) = feed_prefixed(w, "command:") else {
            return msg(cx, Rect::new(r.x, y, r.w, r.bottom() - y), "waiting for the command...");
        };
        let (text, col) = match d["error"].as_str() {
            Some(e) => (e.to_string(), color([0xff, 0x5c, 0x5c])),
            None => (d["output"].as_str().unwrap_or("").to_string(), cx.fg()),
        };
        let size = ((r.bottom() - y) / 4.0).clamp(12.0, 26.0);
        let mut row = 0;
        for line in text.lines() {
            for part in cx.fonts.wrap(line, size, r.w, Weight::Regular) {
                let mid = y + (row as f32 + 0.5) * size * 1.3;
                if mid + size / 2.0 > r.bottom() {
                    return;
                }
                text_mid(cx, &part, r.x, mid, size, r.w, Weight::Regular, col);
                row += 1;
            }
        }
    }
}

// ------------------------------------------------------------------ app console

struct Console;

fn console_layout(r: Rect, n: usize, dial: bool) -> (Vec<Rect>, Option<(f32, f32, f32)>) {
    let head = 22.0;
    let body = Rect::new(r.x, r.y + head, r.w, r.h - head);
    let (keys_area, dial_c) = if dial && body.w > 220.0 {
        let d = body.h.min(body.w * 0.4);
        (Rect::new(body.x, body.y, body.w - d - 10.0, body.h), Some((body.right() - d / 2.0, body.y + body.h / 2.0, d / 2.0)))
    } else {
        (body, None)
    };
    (grid(keys_area, n, 3), dial_c)
}

fn profile(w: &WidgetView) -> (String, Option<(Vec<String>, bool)>) {
    let exe = feed(w, "fgapp").and_then(|(d, _)| d["exe"].as_str().map(str::to_string)).unwrap_or_default();
    let p = console_profile(&lines(w, "profiles"), &exe);
    (exe, p)
}

impl WidgetImpl for Console {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = inner(rect);
        if let Some((d, _)) = feed(w, "fgapp") {
            if d["supported"] == json!(false) {
                return msg(cx, r, "App console: Windows only");
            }
        }
        let (exe, p) = profile(w);
        text_mid(cx, if exe.is_empty() { "…" } else { &exe }, r.x, r.y + 8.0, 13.0, r.w, Weight::Bold, cx.muted());
        let Some((labels, has_dial)) = p else {
            return msg(cx, Rect::new(r.x, r.y + 22.0, r.w, r.h - 22.0), "No keys for this app. Add a line like  app.exe: Undo=ctrl+z  in the widget settings.");
        };
        let (rects, dial) = console_layout(r, labels.len(), w.opt_bool("dial", true) && has_dial);
        for (l, rc) in labels.iter().zip(&rects) {
            key_cap(cx, *rc, "", l, "", true);
        }
        if let Some((x, y, rad)) = dial {
            ring(x, y, rad * 0.9, rad * 0.22, cx.track());
            crate::ui::shapes::arc(x, y, rad * 0.8, 4.0, 3.5, 5.9, cx.accent());
            text_center(cx, "‹   ›", x, y, rad * 0.4, rad * 1.4, Weight::Bold, cx.fg());
        }
        if !w.opt_bool("control", false) {
            text_center(cx, "keys are not sent: enable 'Send keys' in settings", r.x + r.w / 2.0, r.bottom() - 6.0, 11.0, r.w, Weight::Regular, cx.muted());
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        let w = cx.view;
        if !w.opt_bool("control", false) {
            cx.toast("Turn on 'Send keys to the computer' in the widget settings");
            return None;
        }
        let (_, p) = profile(w);
        let (labels, has_dial) = p?;
        let (rects, dial) = console_layout(inner(rect), labels.len(), w.opt_bool("dial", true) && has_dial);
        if let Some(i) = rects.iter().position(|r| r.contains(pos.x, pos.y)) {
            return Some(Action::with_args("console.key", json!({ "slot": i })));
        }
        let (x, y, rad) = dial?;
        if (pos.x - x).hypot(pos.y - y) <= rad {
            let side = if pos.x < x { "left" } else { "right" };
            return Some(Action::with_args("console.key", json!({ "dial": side })));
        }
        None
    }
}
