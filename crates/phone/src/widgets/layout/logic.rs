//! Pure logic of the layout widgets.

use crate::core::layout::Rect;

/// Next index in a ring of `n` items after moving by `delta` (wraps).
pub fn step(index: usize, n: usize, delta: i32) -> usize {
    if n == 0 {
        return 0;
    }
    (index as i64 + delta as i64).rem_euclid(n as i64) as usize
}

/// Is it time to rotate? `interval` is in seconds; `0` (or less) means "only when swiped".
pub fn rotation_due(now: f64, last_switch: f64, interval: f64, n: usize) -> bool {
    n > 1 && interval > 0.0 && now - last_switch >= interval
}

/// Smooth 0..1 easing of a transition that started at `start` and lasts `dur` seconds.
pub fn ease(now: f64, start: f64, dur: f64) -> f32 {
    let t = ((now - start) / dur.max(1e-6)).clamp(0.0, 1.0) as f32;
    t * t * (3.0 - 2.0 * t)
}

/// Width of the strip at the right edge that holds the indicator dots.
pub const DOT_STRIP: f32 = 18.0;

/// Area children draw into: the stack rect minus the dot strip.
pub fn content_rect(rect: Rect, dots: bool, n: usize) -> Rect {
    if dots && n > 1 {
        Rect::new(rect.x, rect.y, rect.w - DOT_STRIP, rect.h)
    } else {
        rect
    }
}

/// Centres of the `n` indicator dots (a column at the right edge, top to bottom).
pub fn dot_centers(rect: Rect, n: usize) -> Vec<(f32, f32)> {
    let spacing = 14.0f32.min((rect.h - 16.0).max(0.0) / n.max(1) as f32).max(6.0);
    let total = spacing * (n.saturating_sub(1)) as f32;
    let top = rect.y + rect.h / 2.0 - total / 2.0;
    (0..n)
        .map(|i| (rect.right() - DOT_STRIP / 2.0, top + spacing * i as f32))
        .collect()
}

/// Which dot (if any) a tap at `(x, y)` hit: the whole strip counts, nearest dot wins.
pub fn dot_hit(rect: Rect, n: usize, x: f32, y: f32) -> Option<usize> {
    if n < 2 || x < rect.right() - DOT_STRIP || x >= rect.right() {
        return None;
    }
    dot_centers(rect, n)
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 .1 - y).abs().total_cmp(&(b.1 .1 - y).abs()))
        .map(|(i, _)| i)
}

/// Indices into `pages` shown by `pagebuttons`: the pages named in `ids` in that order (unknown ids
/// are skipped), or every page when `ids` is empty / matches nothing.
pub fn visible_pages(pages: &[(String, String)], ids: &[String]) -> Vec<usize> {
    let chosen: Vec<usize> = ids
        .iter()
        .filter_map(|id| pages.iter().position(|(p, _)| p == id))
        .collect();
    if chosen.is_empty() {
        (0..pages.len()).collect()
    } else {
        chosen
    }
}

/// Button text of a page: `labels` entries `id=title` win, then the page title, then its id.
pub fn button_label(page: &(String, String), labels: &[String]) -> String {
    labels
        .iter()
        .filter_map(|l| l.split_once('='))
        .find(|(id, t)| id.trim() == page.0 && !t.trim().is_empty())
        .map(|(_, t)| t.trim().to_string())
        .unwrap_or_else(|| {
            if page.1.is_empty() {
                page.0.clone()
            } else {
                page.1.clone()
            }
        })
}

/// Lay `n` buttons out in `area`: the column count whose cells are closest to a 2.6:1 button.
pub fn button_rects(area: Rect, n: usize, gap: f32) -> Vec<Rect> {
    if n == 0 || area.w <= 0.0 || area.h <= 0.0 {
        return Vec::new();
    }
    let mut best = (1usize, f32::MAX);
    for cols in 1..=n {
        let rows = n.div_ceil(cols);
        let cw = (area.w - gap * (cols - 1) as f32) / cols as f32;
        let ch = (area.h - gap * (rows - 1) as f32) / rows as f32;
        if cw <= 4.0 || ch <= 4.0 {
            continue;
        }
        let score = (cw / ch / 2.6).ln().abs();
        if score < best.1 {
            best = (cols, score);
        }
    }
    let cols = best.0;
    let rows = n.div_ceil(cols);
    let cw = ((area.w - gap * (cols - 1) as f32) / cols as f32).max(1.0);
    let ch = ((area.h - gap * (rows - 1) as f32) / rows as f32).max(1.0);
    (0..n)
        .map(|i| {
            let (c, r) = (i % cols, i / cols);
            Rect::new(
                area.x + c as f32 * (cw + gap),
                area.y + r as f32 * (ch + gap),
                cw,
                ch,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages() -> Vec<(String, String)> {
        vec![
            ("home".into(), "Home".into()),
            ("sys".into(), "".into()),
            ("fun".into(), "Fun".into()),
        ]
    }

    #[test]
    fn ring_steps_wrap() {
        assert_eq!(step(0, 3, -1), 2);
        assert_eq!(step(2, 3, 1), 0);
        assert_eq!(step(1, 3, 1), 2);
        assert_eq!(step(0, 0, 1), 0);
    }

    #[test]
    fn rotation_rules() {
        assert!(!rotation_due(100.0, 0.0, 0.0, 3), "0 = swipe only");
        assert!(!rotation_due(100.0, 0.0, 10.0, 1), "nothing to rotate");
        assert!(!rotation_due(9.9, 0.0, 10.0, 3));
        assert!(rotation_due(10.0, 0.0, 10.0, 3));
    }

    #[test]
    fn easing_is_monotonic_and_bounded() {
        assert_eq!(ease(0.0, 1.0, 0.3), 0.0);
        assert_eq!(ease(2.0, 1.0, 0.3), 1.0);
        assert!(ease(1.1, 1.0, 0.3) < ease(1.2, 1.0, 0.3));
    }

    #[test]
    fn dots_are_hit_by_the_strip() {
        let r = Rect::new(0.0, 0.0, 200.0, 120.0);
        let c = dot_centers(r, 3);
        assert_eq!(c.len(), 3);
        assert!(c[0].1 < c[1].1 && c[1].1 < c[2].1);
        assert_eq!(dot_hit(r, 3, c[2].0, c[2].1 + 2.0), Some(2));
        assert_eq!(dot_hit(r, 3, c[0].0, 0.0), Some(0));
        assert_eq!(dot_hit(r, 3, 100.0, c[1].1), None, "outside the strip");
        assert_eq!(dot_hit(r, 1, c[0].0, 60.0), None, "single child: no dots");
        assert_eq!(content_rect(r, true, 3).w, 200.0 - DOT_STRIP);
        assert_eq!(content_rect(r, false, 3).w, 200.0);
        assert_eq!(content_rect(r, true, 1).w, 200.0);
    }

    #[test]
    fn page_filtering_and_labels() {
        let p = pages();
        assert_eq!(visible_pages(&p, &[]), [0, 1, 2]);
        assert_eq!(visible_pages(&p, &["fun".into(), "home".into()]), [2, 0]);
        assert_eq!(visible_pages(&p, &["nope".into()]), [0, 1, 2]);
        let labels = vec!["home=Start".to_string(), "bad line".into(), "fun= ".into()];
        assert_eq!(button_label(&p[0], &labels), "Start");
        assert_eq!(button_label(&p[1], &labels), "sys", "falls back to the id");
        assert_eq!(button_label(&p[2], &labels), "Fun", "blank label ignored");
    }

    #[test]
    fn buttons_fill_the_area_without_overlap() {
        let area = Rect::new(10.0, 20.0, 300.0, 100.0);
        for n in 1..=9 {
            let r = button_rects(area, n, 6.0);
            assert_eq!(r.len(), n);
            for (i, a) in r.iter().enumerate() {
                assert!(a.x >= area.x - 0.01 && a.right() <= area.right() + 0.01, "{n}");
                assert!(a.y >= area.y - 0.01 && a.bottom() <= area.bottom() + 0.01, "{n}");
                for b in &r[i + 1..] {
                    let hit = a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom();
                    assert!(!hit, "{n}: buttons overlap");
                }
            }
        }
        assert!(button_rects(area, 0, 6.0).is_empty());
        // a wide strip lays out in one row, a tall one in one column
        assert!(button_rects(Rect::new(0.0, 0.0, 600.0, 60.0), 3, 6.0).iter().all(|r| r.y == 0.0));
        assert!(button_rects(Rect::new(0.0, 0.0, 80.0, 400.0), 3, 6.0).iter().all(|r| r.x == 0.0));
    }
}
