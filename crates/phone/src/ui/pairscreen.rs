//! Pairing screen: host + code fields and an on-screen keypad.

use crate::ui::screen::mouse_position;
use macroquad::prelude::*;

use super::shapes::{color, rounded_rect};
use super::text::Weight;
use super::App;
use crate::core::i18n::{t, t_args};
use crate::core::layout::Rect;
use crate::core::manager::PairProgress;
use crate::core::model::Palette;
use crate::core::pairform::{key_at, keypad_layout, Field, Key};

pub fn frame(app: &mut App, w: f32, h: f32, pal: Palette) {
    let landscape = w >= h;
    let margin = 10.0;
    let (info, pad) = if landscape {
        (
            Rect::new(margin, margin, w * 0.46 - margin, h - 2.0 * margin),
            Rect::new(w * 0.48, margin, w * 0.52 - margin, h - 2.0 * margin),
        )
    } else {
        (
            Rect::new(margin, margin + 20.0, w - 2.0 * margin, h * 0.38),
            Rect::new(margin, h * 0.44, w - 2.0 * margin, h * 0.54 - margin),
        )
    };
    let keys = keypad_layout(pad, 6.0);

    // --- input
    let mut pressed: Option<Key> = None;
    let (mx, my) = mouse_position();
    let host_box = Rect::new(info.x, info.y + 54.0, info.w, 40.0);
    let code_box = Rect::new(info.x, info.y + 120.0, info.w, 40.0);
    if is_mouse_button_pressed(MouseButton::Left) {
        pressed = key_at(&keys, mx, my);
        if host_box.contains(mx, my) {
            app.form.field = Field::Host;
        } else if code_box.contains(mx, my) {
            app.form.field = Field::Code;
        }
    }
    while let Some(c) = get_char_pressed() {
        if !c.is_control() {
            app.form.press(Key::Char(c));
        }
    }
    if is_key_pressed(KeyCode::Backspace) {
        app.form.press(Key::Backspace);
    }
    if is_key_pressed(KeyCode::Tab) {
        app.form.press(Key::NextField);
    }
    let mut submit = is_key_pressed(KeyCode::Enter);
    if is_key_down(KeyCode::LeftControl) && is_key_pressed(KeyCode::V) {
        if let Some(clip) = macroquad::miniquad::window::clipboard_get() {
            app.form.paste(&clip);
        }
    }
    match pressed {
        Some(Key::Submit) => submit = true,
        Some(k) => app.form.press(k),
        None => {}
    }
    if submit {
        if let (Some(req), Some(h)) = (app.form.request(), &app.handle) {
            h.claim(req);
        }
    }

    // --- drawing
    let fonts = &app.fonts;
    let (fg, muted, accent) = (color(pal.fg), color(pal.muted()), color(pal.accent));
    fonts.draw_fit(
        t("p.pair.title"),
        info.x,
        info.y + 26.0,
        24.0,
        info.w,
        0.0,
        Weight::Bold,
        fg,
    );
    for (label, value, rect, field) in [
        (t("p.pair.host"), &app.form.host, host_box, Field::Host),
        (t("p.pair.code"), &app.form.code, code_box, Field::Code),
    ] {
        fonts.draw_fit(
            label,
            rect.x,
            rect.y - 6.0,
            13.0,
            rect.w,
            0.0,
            Weight::Regular,
            muted,
        );
        rounded_rect(rect, 8.0, color(pal.card()));
        if app.form.field == field {
            let b = 2.0;
            rounded_rect(rect, 8.0, accent);
            rounded_rect(
                Rect::new(rect.x + b, rect.y + b, rect.w - 2.0 * b, rect.h - 2.0 * b),
                7.0,
                color(pal.card()),
            );
        }
        let shown = if value.is_empty() {
            String::new()
        } else {
            value.to_string()
        };
        fonts.draw_fit(
            &shown,
            rect.x + 10.0,
            rect.y + 27.0,
            22.0,
            rect.w - 20.0,
            0.0,
            Weight::Bold,
            fg,
        );
    }
    let status = match &app.snap.pair {
        PairProgress::Idle => t("p.pair.usb").to_string(),
        PairProgress::Working => t("p.pair.working").to_string(),
        PairProgress::Done { pc, check } => t_args("p.pair.done", &[("pc", pc), ("check", check)]),
        PairProgress::Failed(e) => t_args("p.pair.failed", &[("err", e)]),
    };
    let status_col = if matches!(app.snap.pair, PairProgress::Failed(_)) {
        Color::from_rgba(0xff, 0x5c, 0x5c, 255)
    } else {
        muted
    };
    fonts.draw_fit(
        &status,
        info.x,
        info.y + 190.0,
        13.0,
        info.w,
        0.0,
        Weight::Regular,
        status_col,
    );
    fonts.draw_fit(
        &t_args("p.pair.link", &[("state", app.snap.conn_label())]),
        info.x,
        info.y + 210.0,
        12.0,
        info.w,
        0.0,
        Weight::Regular,
        muted,
    );
    if app.force_pair {
        let close = Rect::new(info.right() - 90.0, info.y, 90.0, 30.0);
        rounded_rect(close, 8.0, color(pal.card()));
        fonts.draw_fit(
            t("p.pair.back"),
            close.x + close.w / 2.0,
            close.y + 20.0,
            15.0,
            close.w - 8.0,
            0.5,
            Weight::Bold,
            fg,
        );
        if is_mouse_button_pressed(MouseButton::Left) && close.contains(mx, my) {
            app.force_pair = false;
        }
    }
    for (key, r) in &keys {
        let label = match key {
            Key::Char(c) => c.to_string(),
            Key::Backspace => "<".into(),
            Key::NextField => t("p.pair.next").to_string(),
            Key::Submit => t("p.pair.go").to_string(),
        };
        let bg = match key {
            Key::Submit if app.form.can_submit() => accent,
            _ => color(pal.card()),
        };
        rounded_rect(*r, 8.0, bg);
        let tc = if matches!(key, Key::Submit) && app.form.can_submit() {
            color(pal.bg)
        } else {
            fg
        };
        fonts.draw_fit(
            &label,
            r.x + r.w / 2.0,
            r.y + r.h / 2.0 + 7.0,
            22.0,
            r.w - 8.0,
            0.5,
            Weight::Bold,
            tc,
        );
    }
}
