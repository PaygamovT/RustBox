//! A small full-screen text editor with an on-screen keyboard (the Android soft keyboard is not
//! reachable from macroquad). Widgets call [`open`] from a tap; the shell calls [`is_open`] to
//! pause its own gestures and [`frame`] once per frame, which draws the editor and returns the
//! finished `(page, widget, data document)` when the user saves.
//!
//! The editor keeps the caret at the end of the text (type, backspace, new line). A physical
//! keyboard (desktop preview) works as well.

#![allow(clippy::missing_const_for_thread_local)] // reported even for the `const` initializer

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

use macroquad::prelude::*;
use crate::ui::screen::{mouse_position};
use serde_json::Value;

use crate::core::layout::Rect;
use crate::core::model::Palette;
use crate::core::phrases::tr;
use crate::ui::shapes::{color, rounded_rect, with_alpha};
use crate::ui::text::{Align, Fonts, Weight};

/// What a widget asks the user to edit.
pub struct Request {
    pub page: String,
    pub widget: String,
    pub title: String,
    pub text: String,
    /// Enter inserts a new line (otherwise it saves).
    pub multiline: bool,
    pub max_len: usize,
    /// Builds the widget's new data document from the saved text.
    pub finish: Box<dyn FnOnce(String) -> Value>,
}

/// A key of the on-screen keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Backspace,
    Enter,
    Shift,
    Symbols,
    /// Between the letters of the panel's language and the Latin ones.
    Lang,
    Space,
    Save,
    Cancel,
}

/// Editing model without any drawing: text, shift state and keyboard layer.
#[derive(Debug, Clone, Default)]
pub struct Editor {
    pub text: String,
    pub multiline: bool,
    pub max_len: usize,
    pub shift: bool,
    pub symbols: bool,
    /// Letters of the panel's language, when it does not write with the Latin ones.
    pub native: Option<Letters>,
    pub latin: bool,
}

/// What a key press asks the shell to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Editing,
    Save,
    Cancel,
}

impl Editor {
    pub fn new(text: &str, multiline: bool, max_len: usize) -> Self {
        Editor {
            text: text.chars().take(max_len).collect(),
            multiline,
            max_len,
            shift: false,
            symbols: false,
            native: native_letters(crate::core::i18n::lang()),
            latin: LATIN.load(Ordering::Relaxed),
        }
    }

    fn letters(&self) -> Letters {
        self.native.filter(|_| !self.latin).unwrap_or(LATIN_LETTERS)
    }

    fn push(&mut self, c: char) {
        if self.text.chars().count() < self.max_len {
            self.text.push(c);
        }
    }

    pub fn press(&mut self, key: Key) -> Outcome {
        match key {
            Key::Char(c) => {
                let c = if self.shift && !self.symbols {
                    c.to_uppercase().next().unwrap_or(c)
                } else {
                    c
                };
                self.push(c);
                self.shift = false;
            }
            Key::Space => self.push(' '),
            Key::Backspace => {
                self.text.pop();
            }
            Key::Enter if self.multiline => self.push('\n'),
            Key::Enter | Key::Save => return Outcome::Save,
            Key::Shift => self.shift = !self.shift,
            Key::Symbols => self.symbols = !self.symbols,
            Key::Lang => {
                self.symbols = false;
                self.latin = !self.latin;
            }
            Key::Cancel => return Outcome::Cancel,
        }
        Outcome::Editing
    }
}

/// A key with its screen rectangle and label.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyBtn {
    pub rect: Rect,
    pub key: Key,
    pub label: String,
}

/// The three rows of letters.
type Letters = [&'static str; 3];
const LATIN_LETTERS: Letters = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
const DIGITS: &str = "1234567890";
const SYMBOLS: Letters = ["-/:;()$&@\"", ".,?!'#%+=*", "[]{}<>_"];

/// The alphabet used last, for the next text.
static LATIN: AtomicBool = AtomicBool::new(false);

fn native_letters(lang: &str) -> Option<Letters> {
    match lang {
        "ru" => Some(["йцукенгшщзхъ", "фывапролджэ", "ячсмитьбюё"]),
        "uk" => Some(["йцукенгшщзхї", "фівапролджє", "ячсмитьбюґ"]),
        _ => None,
    }
}

/// Keyboard keys laid out inside `area` (5 rows).
pub fn layout(area: Rect, ed: &Editor) -> Vec<KeyBtn> {
    let rows = if ed.symbols { SYMBOLS } else { ed.letters() };
    let gap = 4.0;
    let row_h = (area.h - gap * 4.0) / 5.0;
    let mut out = Vec::new();
    let mut push_row = |ri: usize, items: Vec<(Key, String, f32)>| {
        // 11 keys fill the width; a longer row gets narrower keys
        let units = items.iter().map(|i| i.2).sum::<f32>();
        let gaps = gap * (items.len() as f32 - 1.0);
        let unit = ((area.w - gap * 10.0) / 11.0).min((area.w - gaps) / units);
        let total = units * unit + gaps;
        let mut x = area.x + (area.w - total) / 2.0;
        let y = area.y + ri as f32 * (row_h + gap);
        for (key, label, units) in items {
            let w = units * unit;
            out.push(KeyBtn { rect: Rect::new(x, y, w, row_h), key, label });
            x += w + gap;
        }
    };
    let chars = |s: &str| -> Vec<(Key, String, f32)> {
        s.chars().map(|c| (Key::Char(c), c.to_string(), 1.0)).collect()
    };
    let mut r0 = chars(DIGITS);
    r0.push((Key::Backspace, "<-".into(), 1.0));
    push_row(0, r0);
    push_row(1, chars(rows[0]));
    push_row(2, chars(rows[1]));
    let mut r3 = vec![(Key::Shift, "Aa".to_string(), 1.5)];
    r3.extend(chars(rows[2]));
    r3.push((Key::Backspace, "<-".into(), 1.5));
    push_row(3, r3);
    let first = |l: Letters| l[0].chars().take(3).collect::<String>();
    let mut r4 = vec![(Key::Symbols, if ed.symbols { first(ed.letters()) } else { "?123".into() }, 1.5)];
    if let Some(native) = ed.native {
        // names the letters it switches to
        r4.push((Key::Lang, first(if ed.latin { native } else { LATIN_LETTERS }), 1.3));
    }
    r4.extend([
        (Key::Char(','), ",".into(), 1.0),
        (Key::Space, tr("space").into_owned(), if ed.native.is_some() { 3.7 } else { 5.0 }),
        (Key::Char('.'), ".".into(), 1.0),
        (Key::Enter, if ed.multiline { tr("new line").into_owned() } else { "OK".into() }, 2.0),
    ]);
    push_row(4, r4);
    out
}

/// The key under `(x, y)`.
pub fn key_at(keys: &[KeyBtn], x: f32, y: f32) -> Option<Key> {
    keys.iter().find(|k| k.rect.contains(x, y)).map(|k| k.key)
}

struct Session {
    req: Request,
    ed: Editor,
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

/// Start editing (replaces an editor that is already open).
pub fn open(req: Request) {
    let ed = Editor::new(&req.text, req.multiline, req.max_len);
    SESSION.with(|s| *s.borrow_mut() = Some(Session { req, ed }));
}

/// Is an editor on screen?
pub fn is_open() -> bool {
    SESSION.with(|s| s.borrow().is_some())
}

/// Close the editor without saving.
pub fn close() {
    SESSION.with(|s| {
        if let Some(s) = s.borrow_mut().take() {
            LATIN.store(s.ed.latin, Ordering::Relaxed);
        }
    });
}

/// Debug builds only: `RUSTBOX_TEXTINPUT_DEMO=1` opens the editor once at start-up (for screenshots).
#[cfg(debug_assertions)]
fn demo_open() {
    thread_local! {
        static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if std::env::var_os("RUSTBOX_TEXTINPUT_DEMO").is_some() && !DONE.with(|d| d.replace(true)) {
        open(Request {
            page: String::new(),
            widget: String::new(),
            title: "Note".into(),
            text: "Buy milk\nCall mom".into(),
            multiline: true,
            max_len: 2000,
            finish: Box::new(|t| serde_json::json!({ "text": t })),
        });
    }
}

/// Frame geometry: `(top bar, text area, keyboard)`.
pub fn regions(w: f32, h: f32) -> (Rect, Rect, Rect) {
    let m = 6.0;
    let bar = Rect::new(m, m, w - 2.0 * m, 34.0);
    let text_h = (h * 0.26).clamp(52.0, 130.0);
    let text = Rect::new(m, bar.bottom() + m, w - 2.0 * m, text_h);
    let kb_h = (h - text.bottom() - 2.0 * m).clamp(60.0, 5.0 * 54.0 + 16.0);
    let kb = Rect::new(m, h - m - kb_h, w - 2.0 * m, kb_h);
    (bar, text, kb)
}

fn bar_buttons(bar: Rect) -> (Rect, Rect) {
    let bw = (bar.w * 0.22).clamp(70.0, 120.0);
    (
        Rect::new(bar.right() - 2.0 * bw - 8.0, bar.y, bw, bar.h),
        Rect::new(bar.right() - bw, bar.y, bw, bar.h),
    )
}

/// Draw the editor and handle input. Returns the data to store when the user saved.
pub fn frame(fonts: &Fonts, pal: Palette, w: f32, h: f32) -> Option<(String, String, Value)> {
    #[cfg(debug_assertions)]
    demo_open();
    let finished = SESSION.with(|cell| {
        let mut slot = cell.borrow_mut();
        let sess = slot.as_mut()?;
        let (bar, text_r, kb_r) = regions(w, h);
        let keys = layout(kb_r, &sess.ed);
        let (cancel_r, save_r) = bar_buttons(bar);
        let (mx, my) = mouse_position();
        let down = is_mouse_button_down(MouseButton::Left);

        let mut out = Outcome::Editing;
        if is_mouse_button_released(MouseButton::Left) {
            if cancel_r.contains(mx, my) {
                out = sess.ed.press(Key::Cancel);
            } else if save_r.contains(mx, my) {
                out = sess.ed.press(Key::Save);
            } else if let Some(k) = key_at(&keys, mx, my) {
                out = sess.ed.press(k);
            }
        }
        while let Some(c) = get_char_pressed() {
            if !c.is_control() {
                sess.ed.press(Key::Char(c));
                sess.ed.shift = false;
            }
        }
        if is_key_pressed(KeyCode::Backspace) {
            sess.ed.press(Key::Backspace);
        }
        if is_key_pressed(KeyCode::Enter) {
            out = if sess.ed.multiline && !is_key_down(KeyCode::LeftControl) {
                sess.ed.press(Key::Enter)
            } else {
                Outcome::Save
            };
        }
        if is_key_pressed(KeyCode::Escape) {
            out = Outcome::Cancel;
        }

        // --- drawing
        let (bg, fg, muted, accent) = (color(pal.bg), color(pal.fg), color(pal.muted()), color(pal.accent));
        draw_rectangle(0.0, 0.0, w, h, bg);
        fonts.draw_aligned(&tr(&sess.req.title), bar.x + 4.0, bar.y + 23.0, bar.w - 2.0 * 130.0, 16.0, Align::Left, Weight::Bold, fg);
        for (r, label, primary) in [(cancel_r, "Cancel", false), (save_r, "Save", true)] {
            let hot = down && r.contains(mx, my);
            let fill = if primary { accent } else { color(crate::core::model::mix(pal.card(), pal.fg, 0.12)) };
            rounded_rect(r, 8.0, if hot { with_alpha(pal.fg, 0.5) } else { fill });
            let tc = if primary { color(pal.bg) } else { fg };
            fonts.draw_fit(&tr(label), r.x + r.w / 2.0, r.y + 22.0, 15.0, r.w - 10.0, 0.5, Weight::Bold, tc);
        }
        rounded_rect(text_r, 8.0, color(pal.card()));
        let size = 16.0;
        let lines = fonts.wrap(&sess.ed.text, size, text_r.w - 16.0, Weight::Regular);
        let line_h = size * 1.3;
        let fit = ((text_r.h - 12.0) / line_h).floor().max(1.0) as usize;
        let first = lines.len().saturating_sub(fit);
        let mut y = text_r.y + 6.0 + size;
        let mut last_w = 0.0;
        for l in &lines[first..] {
            fonts.draw(l, text_r.x + 8.0, y, size, Weight::Regular, fg);
            last_w = fonts.width(l, size, Weight::Regular);
            y += line_h;
        }
        if sess.ed.text.is_empty() {
            fonts.draw(&tr("Type with the keyboard below"), text_r.x + 8.0, text_r.y + 6.0 + size, size, Weight::Regular, muted);
        }
        if (get_time() * 2.0) as i64 % 2 == 0 {
            let cy = y - line_h;
            let tail_new_line = sess.ed.text.ends_with('\n');
            let (cx, cy) = if tail_new_line { (text_r.x + 8.0, cy + line_h) } else { (text_r.x + 9.0 + last_w, cy) };
            draw_rectangle(cx, cy - size + 2.0, 2.0, size, accent);
        }
        let count = format!("{}/{}", sess.ed.text.chars().count(), sess.ed.max_len);
        fonts.draw_aligned(&count, text_r.x, text_r.bottom() - 6.0, text_r.w - 8.0, 11.0, Align::Right, Weight::Regular, muted);
        for k in &keys {
            let special = !matches!(k.key, Key::Char(_) | Key::Space);
            let on = (k.key == Key::Shift && sess.ed.shift) || (k.key == Key::Symbols && sess.ed.symbols);
            let hot = down && k.rect.contains(mx, my);
            let fill = if hot {
                with_alpha(pal.fg, 0.4)
            } else if on {
                accent
            } else {
                color(crate::core::model::mix(pal.card(), pal.fg, if special { 0.14 } else { 0.07 }))
            };
            rounded_rect(k.rect, 6.0, fill);
            let label = match (k.key, sess.ed.shift && !sess.ed.symbols) {
                (Key::Char(c), true) => c.to_uppercase().collect::<String>(),
                _ => k.label.clone(),
            };
            let tc = if on { color(pal.bg) } else { fg };
            let ts = (k.rect.h * 0.46).clamp(11.0, 20.0);
            fonts.draw_fit(&label, k.rect.x + k.rect.w / 2.0, k.rect.y + k.rect.h / 2.0 + ts * 0.35, ts, k.rect.w - 6.0, 0.5, Weight::Regular, tc);
        }

        match out {
            Outcome::Editing => None,
            Outcome::Cancel => Some(None),
            Outcome::Save => Some(Some(sess.ed.text.clone())),
        }
    });
    match finished? {
        None => {
            close();
            None
        }
        Some(text) => {
            let sess = SESSION.with(|s| s.borrow_mut().take())?;
            LATIN.store(sess.ed.latin, Ordering::Relaxed);
            let doc = (sess.req.finish)(text);
            Some((sess.req.page, sess.req.widget, doc))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_shift_backspace_and_limits() {
        let mut e = Editor::new("", false, 5);
        e.press(Key::Shift);
        e.press(Key::Char('a'));
        assert_eq!(e.text, "A");
        assert!(!e.shift, "shift is one-shot");
        e.press(Key::Char('b'));
        e.press(Key::Space);
        e.press(Key::Char('c'));
        e.press(Key::Char('d'));
        e.press(Key::Char('e'));
        assert_eq!(e.text, "Ab cd", "max length enforced");
        e.press(Key::Backspace);
        assert_eq!(e.text, "Ab c");
        assert_eq!(e.press(Key::Enter), Outcome::Save, "single-line Enter saves");
        assert_eq!(e.press(Key::Cancel), Outcome::Cancel);
    }

    #[test]
    fn multiline_enter_inserts_a_line_break() {
        let mut e = Editor::new("a", true, 50);
        assert_eq!(e.press(Key::Enter), Outcome::Editing);
        e.press(Key::Char('b'));
        assert_eq!(e.text, "a\nb");
        assert_eq!(e.press(Key::Save), Outcome::Save);
    }

    #[test]
    fn symbols_layer_does_not_shift_characters() {
        let mut e = Editor::new("", false, 10);
        e.press(Key::Symbols);
        e.press(Key::Shift);
        e.press(Key::Char('@'));
        assert_eq!(e.text, "@");
        assert!(layout(Rect::new(0.0, 0.0, 400.0, 200.0), &e).iter().any(|k| k.key == Key::Char('@')));
    }

    #[test]
    fn russian_letters_and_back() {
        let mut e = Editor { native: native_letters("ru"), latin: false, ..Editor::new("", false, 10) };
        let has = |e: &Editor, c| layout(Rect::new(0.0, 0.0, 800.0, 200.0), e).iter().any(|k| k.key == Key::Char(c));
        assert!(has(&e, 'ы') && has(&e, 'ё') && !has(&e, 'w'));
        e.press(Key::Shift);
        e.press(Key::Char('д'));
        e.press(Key::Char('а'));
        assert_eq!(e.text, "Да");
        e.press(Key::Lang);
        assert!(has(&e, 'w') && !has(&e, 'ы'));
        let english = Editor { native: None, ..Editor::new("", false, 10) };
        assert!(!layout(Rect::new(0.0, 0.0, 800.0, 200.0), &english).iter().any(|k| k.key == Key::Lang));
    }

    #[test]
    fn keyboard_layout_fits_the_area_without_overlaps() {
        for (w, h, symbols, lang) in [(768.0, 210.0, false, "en"), (348.0, 340.0, true, "en"), (768.0, 210.0, false, "ru"), (348.0, 340.0, false, "ru")] {
            let area = Rect::new(6.0, 100.0, w, h);
            let keys = layout(area, &Editor { native: native_letters(lang), latin: false, symbols, ..Editor::new("", true, 10) });
            assert!(keys.len() > 35);
            for k in &keys {
                assert!(k.rect.x >= area.x - 0.01 && k.rect.right() <= area.right() + 0.01, "{k:?}");
                assert!(k.rect.y >= area.y - 0.01 && k.rect.bottom() <= area.bottom() + 0.01, "{k:?}");
                assert!(k.rect.w > 12.0 && k.rect.h > 12.0);
            }
            for (i, a) in keys.iter().enumerate() {
                for b in &keys[i + 1..] {
                    let overlap = a.rect.x < b.rect.right() - 0.1
                        && b.rect.x < a.rect.right() - 0.1
                        && a.rect.y < b.rect.bottom() - 0.1
                        && b.rect.y < a.rect.bottom() - 0.1;
                    assert!(!overlap, "{a:?} overlaps {b:?}");
                }
            }
            let c = keys.iter().find(|k| matches!(k.key, Key::Char('5'))).unwrap();
            assert_eq!(key_at(&keys, c.rect.x + 2.0, c.rect.y + 2.0), Some(Key::Char('5')));
        }
    }

    #[test]
    fn regions_leave_room_for_the_keyboard_in_landscape() {
        let (bar, text, kb) = regions(780.0, 360.0);
        assert!(bar.bottom() < text.y && text.bottom() < kb.y);
        assert!(kb.h > 150.0, "keyboard height {}", kb.h);
        assert!(kb.bottom() <= 360.0);
    }
}
