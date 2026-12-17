//! Page navigation and touch gestures (pure, no UI toolkit).

use rustbox_protocol::Page;

/// Current page index within `count` pages. Does not wrap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pager {
    count: usize,
    current: usize,
}

impl Pager {
    pub fn new(count: usize) -> Self {
        Pager { count, current: 0 }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn current(&self) -> usize {
        self.current
    }

    /// The page list changed; keep the index in range.
    pub fn set_count(&mut self, count: usize) {
        self.count = count;
        self.current = self.current.min(count.saturating_sub(1));
    }

    /// Move by `delta` pages; false when already at the edge.
    pub fn step(&mut self, delta: i32) -> bool {
        let target = self.current as i64 + delta as i64;
        if target < 0 || target >= self.count as i64 {
            return false;
        }
        self.current = target as usize;
        delta != 0
    }

    pub fn goto(&mut self, index: usize) -> bool {
        if index >= self.count || index == self.current {
            return false;
        }
        self.current = index;
        true
    }

    /// Jump to the page with this id (agent `page` event).
    pub fn goto_id(&mut self, pages: &[Page], id: &str) -> bool {
        pages
            .iter()
            .position(|p| p.id == id)
            .is_some_and(|i| self.goto(i))
    }

    /// Apply a swipe: a left swipe reveals the next page.
    pub fn apply_swipe(&mut self, s: Swipe) -> bool {
        match s {
            Swipe::Left => self.step(1),
            Swipe::Right => self.step(-1),
        }
    }
}

/// Direction the finger moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Swipe {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GestureConfig {
    /// A slow drag must cover this fraction of the screen width.
    pub min_fraction: f32,
    /// A fast flick may be shorter, but at least this many pixels.
    pub flick_min_px: f32,
    /// Flick speed in px per ms.
    pub flick_speed: f32,
    /// Horizontal travel must exceed vertical travel by this factor.
    pub axis_ratio: f32,
    /// Movement below this is a tap, not a drag (px).
    pub tap_slop: f32,
    /// Presses longer than this are not taps (ms).
    pub tap_max_ms: f32,
    /// A press held still this long is a long press (ms).
    pub long_press_ms: f32,
}

impl Default for GestureConfig {
    fn default() -> Self {
        GestureConfig {
            min_fraction: 0.25,
            flick_min_px: 40.0,
            flick_speed: 0.5,
            axis_ratio: 1.5,
            tap_slop: 12.0,
            tap_max_ms: 600.0,
            long_press_ms: 500.0,
        }
    }
}

/// Decide whether a finished drag is a page swipe.
pub fn classify_swipe(
    dx: f32,
    dy: f32,
    dt_ms: f32,
    screen_width: f32,
    cfg: &GestureConfig,
) -> Option<Swipe> {
    if dx.abs() < cfg.axis_ratio * dy.abs() {
        return None;
    }
    let far = dx.abs() >= screen_width * cfg.min_fraction;
    let fast = dx.abs() >= cfg.flick_min_px && dx.abs() / dt_ms.max(1.0) >= cfg.flick_speed;
    if !(far || fast) {
        return None;
    }
    Some(if dx < 0.0 { Swipe::Left } else { Swipe::Right })
}

/// Is a finished press a tap?
pub fn is_tap(dx: f32, dy: f32, dt_ms: f32, cfg: &GestureConfig) -> bool {
    dx.hypot(dy) <= cfg.tap_slop && dt_ms <= cfg.tap_max_ms
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GestureEvent {
    Tap {
        x: f32,
        y: f32,
    },
    Swipe(Swipe),
    /// A vertical swipe that started at `(x, y)` (`up`: the finger moved up). Page swipes are
    /// horizontal, so widgets such as the stack use vertical ones.
    VSwipe {
        x: f32,
        y: f32,
        up: bool,
    },
    /// Finger lifted without tap or swipe (drag that should snap back).
    Cancelled,
}

/// Tracks one finger. Feed it down/move/up with a millisecond clock.
#[derive(Debug, Clone, Default)]
pub struct Gesture {
    start: Option<(f32, f32, f32)>,
    last: (f32, f32),
    /// A long press already fired for this press (the release is then ignored).
    long_fired: bool,
}

impl Gesture {
    pub fn on_down(&mut self, x: f32, y: f32, t_ms: f32) {
        self.start = Some((x, y, t_ms));
        self.last = (x, y);
        self.long_fired = false;
    }

    /// Poll while the finger is down: returns the press position once, when it
    /// has been held (within the tap slop) for `cfg.long_press_ms`. The release
    /// that follows yields no tap and no swipe.
    pub fn poll_long_press(&mut self, t_ms: f32, cfg: &GestureConfig) -> Option<(f32, f32)> {
        let (sx, sy, st) = self.start?;
        if self.long_fired || t_ms - st < cfg.long_press_ms {
            return None;
        }
        if (self.last.0 - sx).hypot(self.last.1 - sy) > cfg.tap_slop {
            return None;
        }
        self.long_fired = true;
        Some((sx, sy))
    }

    pub fn on_move(&mut self, x: f32, y: f32) {
        if self.start.is_some() {
            self.last = (x, y);
        }
    }

    /// Horizontal drag distance so far, for live page dragging
    /// (zero while still within the tap slop or when the drag is vertical).
    pub fn drag_offset(&self, cfg: &GestureConfig) -> f32 {
        let Some((sx, sy, _)) = self.start else {
            return 0.0;
        };
        let (dx, dy) = (self.last.0 - sx, self.last.1 - sy);
        if dx.abs() <= cfg.tap_slop || dx.abs() < cfg.axis_ratio * dy.abs() {
            0.0
        } else {
            dx
        }
    }

    pub fn on_up(
        &mut self,
        x: f32,
        y: f32,
        t_ms: f32,
        screen_width: f32,
        cfg: &GestureConfig,
    ) -> Option<GestureEvent> {
        let (sx, sy, st) = self.start.take()?;
        if std::mem::take(&mut self.long_fired) {
            return Some(GestureEvent::Cancelled);
        }
        let (dx, dy, dt) = (x - sx, y - sy, t_ms - st);
        if is_tap(dx, dy, dt, cfg) {
            return Some(GestureEvent::Tap { x, y });
        }
        Some(match classify_swipe(dx, dy, dt, screen_width, cfg) {
            Some(s) => GestureEvent::Swipe(s),
            None if dy.abs() >= cfg.flick_min_px && dy.abs() >= cfg.axis_ratio * dx.abs() => {
                GestureEvent::VSwipe {
                    x: sx,
                    y: sy,
                    up: dy < 0.0,
                }
            }
            None => GestureEvent::Cancelled,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(ids: &[&str]) -> Vec<Page> {
        ids.iter()
            .map(|i| Page {
                id: (*i).into(),
                ..Page::default()
            })
            .collect()
    }

    #[test]
    fn long_press_fires_once_and_swallows_the_release() {
        let cfg = GestureConfig::default();
        let mut g = Gesture::default();
        g.on_down(10.0, 10.0, 0.0);
        assert_eq!(g.poll_long_press(100.0, &cfg), None);
        assert_eq!(g.poll_long_press(600.0, &cfg), Some((10.0, 10.0)));
        assert_eq!(g.poll_long_press(700.0, &cfg), None);
        assert_eq!(
            g.on_up(10.0, 10.0, 710.0, 800.0, &cfg),
            Some(GestureEvent::Cancelled)
        );
    }

    #[test]
    fn moving_cancels_long_press_and_short_press_is_a_tap() {
        let cfg = GestureConfig::default();
        let mut g = Gesture::default();
        g.on_down(10.0, 10.0, 0.0);
        g.on_move(80.0, 10.0);
        assert_eq!(g.poll_long_press(900.0, &cfg), None);
        g.on_down(5.0, 5.0, 1000.0);
        assert_eq!(
            g.on_up(6.0, 5.0, 1100.0, 800.0, &cfg),
            Some(GestureEvent::Tap { x: 6.0, y: 5.0 })
        );
    }

    #[test]
    fn vertical_drags_are_vswipes() {
        let cfg = GestureConfig::default();
        let mut g = Gesture::default();
        g.on_down(100.0, 300.0, 0.0);
        assert_eq!(
            g.on_up(110.0, 200.0, 200.0, 800.0, &cfg),
            Some(GestureEvent::VSwipe {
                x: 100.0,
                y: 300.0,
                up: true
            })
        );
        g.on_down(100.0, 100.0, 0.0);
        assert_eq!(
            g.on_up(100.0, 30.0, 200.0, 800.0, &cfg),
            Some(GestureEvent::VSwipe {
                x: 100.0,
                y: 100.0,
                up: true
            })
        );
        g.on_down(100.0, 100.0, 0.0);
        assert_eq!(
            g.on_up(100.0, 180.0, 200.0, 800.0, &cfg),
            Some(GestureEvent::VSwipe {
                x: 100.0,
                y: 100.0,
                up: false
            })
        );
        // too short: still cancelled
        g.on_down(100.0, 100.0, 0.0);
        assert_eq!(
            g.on_up(100.0, 125.0, 200.0, 800.0, &cfg),
            Some(GestureEvent::Cancelled)
        );
    }

    #[test]
    fn pager_does_not_wrap() {
        let mut p = Pager::new(3);
        assert!(!p.step(-1));
        assert!(p.step(1) && p.step(1));
        assert!(!p.step(1));
        assert_eq!(p.current(), 2);
        assert!(p.step(-2));
        assert!(!p.step(0));
    }

    #[test]
    fn pager_clamps_when_pages_shrink() {
        let mut p = Pager::new(5);
        p.goto(4);
        p.set_count(2);
        assert_eq!(p.current(), 1);
        p.set_count(0);
        assert_eq!(p.current(), 0);
        assert!(!p.step(1));
    }

    #[test]
    fn goto_by_id() {
        let ps = pages(&["a", "b", "c"]);
        let mut p = Pager::new(3);
        assert!(p.goto_id(&ps, "c"));
        assert_eq!(p.current(), 2);
        assert!(!p.goto_id(&ps, "c"), "already there");
        assert!(!p.goto_id(&ps, "zzz"));
    }

    #[test]
    fn swipe_directions_and_edges() {
        let mut p = Pager::new(2);
        assert!(!p.apply_swipe(Swipe::Right), "no page before the first");
        assert!(p.apply_swipe(Swipe::Left));
        assert!(!p.apply_swipe(Swipe::Left));
        assert!(p.apply_swipe(Swipe::Right));
    }

    #[test]
    fn swipe_thresholds() {
        let c = GestureConfig::default();
        let w = 800.0;
        // slow but far (>= 25% of width)
        assert_eq!(classify_swipe(-200.0, 5.0, 900.0, w, &c), Some(Swipe::Left));
        assert_eq!(classify_swipe(199.0, 0.0, 900.0, w, &c), None);
        assert_eq!(classify_swipe(200.0, 0.0, 900.0, w, &c), Some(Swipe::Right));
        // short but fast flick
        assert_eq!(classify_swipe(-60.0, 0.0, 80.0, w, &c), Some(Swipe::Left));
        // short and slow
        assert_eq!(classify_swipe(-60.0, 0.0, 400.0, w, &c), None);
        // fast but tiny
        assert_eq!(classify_swipe(-30.0, 0.0, 10.0, w, &c), None);
        // mostly vertical
        assert_eq!(classify_swipe(-300.0, 250.0, 200.0, w, &c), None);
        assert_eq!(
            classify_swipe(-300.0, 150.0, 200.0, w, &c),
            Some(Swipe::Left)
        );
        // zero duration does not divide by zero
        assert_eq!(classify_swipe(-50.0, 0.0, 0.0, w, &c), Some(Swipe::Left));
    }

    #[test]
    fn tap_detection() {
        let c = GestureConfig::default();
        assert!(is_tap(3.0, 4.0, 100.0, &c));
        assert!(!is_tap(13.0, 0.0, 100.0, &c));
        assert!(!is_tap(0.0, 0.0, 700.0, &c));
    }

    #[test]
    fn gesture_tracker() {
        let c = GestureConfig::default();
        let mut g = Gesture::default();
        assert_eq!(g.on_up(0.0, 0.0, 0.0, 800.0, &c), None, "up without down");
        g.on_down(100.0, 100.0, 0.0);
        assert_eq!(
            g.on_up(102.0, 101.0, 80.0, 800.0, &c),
            Some(GestureEvent::Tap { x: 102.0, y: 101.0 })
        );
        g.on_down(500.0, 100.0, 0.0);
        g.on_move(400.0, 105.0);
        assert_eq!(g.drag_offset(&c), -100.0);
        assert_eq!(
            g.on_up(250.0, 105.0, 300.0, 800.0, &c),
            Some(GestureEvent::Swipe(Swipe::Left))
        );
        g.on_down(500.0, 100.0, 0.0);
        g.on_move(480.0, 400.0);
        assert_eq!(g.drag_offset(&c), 0.0, "vertical drags do not move pages");
        assert_eq!(
            g.on_up(480.0, 400.0, 500.0, 800.0, &c),
            Some(GestureEvent::VSwipe {
                x: 500.0,
                y: 100.0,
                up: false
            })
        );
    }
}
