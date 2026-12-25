//! A page that grows out of a tapped widget and covers the whole screen (the weather, the load of
//! the PC). It keeps the finger to itself: a drag scrolls, a pull down from the top closes, and
//! taps are for the page to answer. Left alone it closes, so the panel goes back to its page.

use macroquad::prelude::{
    draw_rectangle, is_key_pressed, is_mouse_button_down, is_mouse_button_pressed,
    is_mouse_button_released, KeyCode, MouseButton,
};

use super::screen::mouse_position;
use super::shapes::{clip_begin, clip_end, color, line};
use super::{pace, style};
use crate::core::layout::Rect;
use crate::core::model::Palette;

/// Seconds to grow to the full screen and back.
const GROW: f64 = 0.22;
/// Closes itself after this many seconds without a touch.
const CLOSE_AFTER: f64 = 120.0;
/// A finger that moved further than this is not a tap.
const SLOP: f32 = 10.0;
/// A pull down of this length closes the page.
const PULL: f32 = 60.0;

struct Touch {
    y: f32,
    /// Scroll position when the finger came down.
    scroll: f32,
    moved: bool,
}

pub struct Sheet {
    /// The widget the page grows out of.
    from: Rect,
    opened: f64,
    closing: Option<f64>,
    touched: f64,
    scroll: f32,
    touch: Option<Touch>,
}

impl Sheet {
    pub fn new(from: Rect, now: f64) -> Sheet {
        Sheet {
            from,
            opened: now,
            closing: None,
            touched: now,
            scroll: 0.0,
            touch: None,
        }
    }

    /// Seconds since the page opened.
    pub fn age(&self, now: f64) -> f64 {
        now - self.opened
    }

    pub fn close(&mut self, now: f64) {
        self.closing.get_or_insert(now);
    }

    /// Handle the finger; `most` is how far the content can scroll. Returns where it tapped.
    pub fn touch(&mut self, now: f64, most: f32) -> Option<(f32, f32)> {
        if is_key_pressed(KeyCode::Escape) || now - self.touched > CLOSE_AFTER {
            self.close(now);
        }
        self.scroll = self.scroll.min(most);
        let (x, y) = mouse_position();
        if is_mouse_button_pressed(MouseButton::Left) {
            self.touch = Some(Touch {
                y,
                scroll: self.scroll,
                moved: false,
            });
        }
        // the touch that opened the page began before it and does not count
        let t = self.touch.as_mut()?;
        self.touched = now;
        let moved = y - t.y;
        t.moved |= moved.abs() > SLOP;
        if t.moved && is_mouse_button_down(MouseButton::Left) {
            self.scroll = (t.scroll - moved).clamp(0.0, most);
        }
        if !is_mouse_button_released(MouseButton::Left) {
            return None;
        }
        let (tapped, pulled) = (!t.moved, t.scroll <= 0.0 && moved > PULL);
        self.touch = None;
        if pulled {
            self.close(now);
        }
        tapped.then_some((x, y))
    }

    /// Where a part of the content is after scrolling.
    pub fn scrolled(&self, r: Rect) -> Rect {
        Rect::new(r.x, r.y - self.scroll, r.w, r.h)
    }

    /// The growing rectangle; `None` when the page is closed.
    fn visible(&self, now: f64, (w, h): (f32, f32)) -> Option<Rect> {
        let k = growth(now, self.opened, self.closing);
        if self.closing.is_some() && k <= 0.0 {
            return None;
        }
        if k < 1.0 {
            pace::want(60.0);
        }
        Some(between(self.from, Rect::new(0.0, 0.0, w, h), k))
    }

    /// Draw the page through the growing rectangle; `false` when it is closed.
    pub fn draw(
        &self,
        now: f64,
        screen: (f32, f32),
        pal: &Palette,
        content: impl FnOnce(),
    ) -> bool {
        let Some(visible) = self.visible(now, screen) else {
            return false;
        };
        if clip_begin(visible) {
            draw_rectangle(0.0, 0.0, screen.0, screen.1, color(pal.bg));
            style::backdrop(screen.0, screen.1, pal);
            content();
        }
        clip_end();
        true
    }

    /// Draw something that scrolls inside a part of the page, after [`Sheet::draw`].
    pub fn draw_part(&self, now: f64, screen: (f32, f32), part: Rect, content: impl FnOnce()) {
        let Some(visible) = self.visible(now, screen) else {
            return;
        };
        if overlap(visible, part).is_some_and(clip_begin) {
            content();
        }
        clip_end();
    }
}

/// The cross that says a tap closes the page.
pub fn cross(x: f32, y: f32, scale: f32, pal: &Palette) {
    let a = 5.5 * scale;
    for d in [-1.0, 1.0] {
        line(
            x - a,
            y - a * d,
            x + a,
            y + a * d,
            2.0 * scale,
            color(pal.muted()),
        );
    }
}

/// How much of the way from the widget (0) to the full screen (1) the page is.
fn growth(now: f64, opened: f64, closing: Option<f64>) -> f32 {
    let ease = |t: f64| 1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3);
    match closing {
        Some(at) => 1.0 - ease((now - at) / GROW) as f32,
        None => ease((now - opened) / GROW) as f32,
    }
}

fn between(a: Rect, b: Rect, k: f32) -> Rect {
    let m = |x: f32, y: f32| x + (y - x) * k;
    Rect::new(m(a.x, b.x), m(a.y, b.y), m(a.w, b.w), m(a.h, b.h))
}

fn overlap(a: Rect, b: Rect) -> Option<Rect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (right, bottom) = (a.right().min(b.right()), a.bottom().min(b.bottom()));
    (right > x && bottom > y).then(|| Rect::new(x, y, right - x, bottom - y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_shows_only_where_the_page_already_is() {
        let page = Rect::new(20.0, 20.0, 50.0, 50.0);
        let part = Rect::new(40.0, 0.0, 100.0, 100.0);
        assert_eq!(overlap(page, part), Some(Rect::new(40.0, 20.0, 30.0, 50.0)));
        assert_eq!(overlap(page, Rect::new(80.0, 0.0, 10.0, 10.0)), None);
    }

    #[test]
    fn it_grows_and_shrinks() {
        assert_eq!(growth(5.0, 5.0, None), 0.0);
        assert_eq!(growth(6.0, 5.0, None), 1.0);
        assert!(growth(5.05, 5.0, None) > 0.3);
        assert_eq!(growth(9.0, 5.0, Some(8.0)), 0.0);
        let (a, b) = (
            Rect::new(10.0, 10.0, 20.0, 20.0),
            Rect::new(0.0, 0.0, 100.0, 50.0),
        );
        assert_eq!((between(a, b, 0.0), between(a, b, 1.0)), (a, b));
    }

    #[test]
    fn closing_twice_does_not_start_it_again() {
        let mut s = Sheet::new(Rect::new(0.0, 0.0, 10.0, 10.0), 1.0);
        assert_eq!(s.age(3.0), 2.0);
        s.close(5.0);
        s.close(6.0);
        assert_eq!(s.closing, Some(5.0));
    }
}
