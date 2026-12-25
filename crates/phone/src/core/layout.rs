//! Layout engine: widgets on the config grid -> pixel rectangles.
//!
//! The 12x6 grid suits a landscape screen. On a portrait screen the grid is
//! transposed (`x<->y`, `w<->h`) so the long axis of the grid follows the long
//! axis of the screen and cells stay roughly square.

use rustbox_protocol::{Grid, Page};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }

    /// Shrink by `d` on every side (never below zero size).
    pub fn inset(&self, d: f32) -> Rect {
        let w = (self.w - 2.0 * d).max(0.0);
        let h = (self.h - 2.0 * d).max(0.0);
        Rect::new(
            self.x + (self.w - w) / 2.0,
            self.y + (self.h - h) / 2.0,
            w,
            h,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    Landscape,
    Portrait,
}

impl Orientation {
    pub fn from_size(w: f32, h: f32) -> Self {
        if h > w {
            Orientation::Portrait
        } else {
            Orientation::Landscape
        }
    }
}

/// Screen margins (display cutouts, gesture bar).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Insets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlacedWidget {
    /// Index into `Page::widgets`.
    pub index: usize,
    pub rect: Rect,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageLayout {
    pub orientation: Orientation,
    /// Area available for widgets (inside insets, above the dots).
    pub content: Rect,
    /// Strip for the page dots.
    pub dots: Rect,
    pub widgets: Vec<PlacedWidget>,
}

impl PageLayout {
    /// Topmost widget at the point (later widgets draw on top).
    pub fn hit_test(&self, x: f32, y: f32) -> Option<usize> {
        self.widgets
            .iter()
            .rev()
            .find(|w| w.rect.contains(x, y))
            .map(|w| w.index)
    }
}

/// Place one grid rectangle. `gap` is both the outer padding and the gutter.
pub fn grid_rect(
    cell: (u32, u32, u32, u32),
    grid: Grid,
    orientation: Orientation,
    area: Rect,
    gap: f32,
) -> Option<Rect> {
    let (x, y, w, h) = cell;
    let (cols, rows, x, y, w, h) = match orientation {
        Orientation::Landscape => (grid.cols, grid.rows, x, y, w, h),
        Orientation::Portrait => (grid.rows, grid.cols, y, x, h, w),
    };
    if cols == 0 || rows == 0 || w == 0 || h == 0 || x + w > cols || y + h > rows {
        return None;
    }
    let unit_w = (area.w - gap * (cols as f32 + 1.0)) / cols as f32;
    let unit_h = (area.h - gap * (rows as f32 + 1.0)) / rows as f32;
    if unit_w <= 0.0 || unit_h <= 0.0 {
        return None;
    }
    Some(Rect::new(
        area.x + gap + x as f32 * (unit_w + gap),
        area.y + gap + y as f32 * (unit_h + gap),
        w as f32 * unit_w + (w - 1) as f32 * gap,
        h as f32 * unit_h + (h - 1) as f32 * gap,
    ))
}

/// `page` without its `hidden` widgets. Their cells go to the neighbour the option `giveTo` names
/// (`left`, `right`; otherwise above or below, else beside), or to several that share the edge;
/// without a neighbour that fits they stay empty.
pub fn give_away(page: &Page, hidden: &[bool]) -> Page {
    let mut out = page.clone();
    let gone = |i: usize| hidden.get(i).copied().unwrap_or(false);
    let mut kept: Vec<_> = (0..page.widgets.len()).filter(|i| !gone(*i)).collect();
    for h in page
        .widgets
        .iter()
        .enumerate()
        .filter(|(i, _)| gone(*i))
        .map(|(_, w)| w)
    {
        let sides: &[usize] = match h.options.get("giveTo").and_then(|v| v.as_str()) {
            Some("left") => &[2],
            Some("right") => &[3],
            _ => &[0, 1, 2, 3],
        };
        for side in sides {
            let touches = |w: &rustbox_protocol::Widget| match side {
                0 => w.y + w.h == h.y && w.x >= h.x && w.x + w.w <= h.x + h.w,
                1 => w.y == h.y + h.h && w.x >= h.x && w.x + w.w <= h.x + h.w,
                2 => w.x + w.w == h.x && w.y >= h.y && w.y + w.h <= h.y + h.h,
                _ => w.x == h.x + h.w && w.y >= h.y && w.y + w.h <= h.y + h.h,
            };
            let near: Vec<usize> = kept
                .iter()
                .copied()
                .filter(|i| touches(&out.widgets[*i]))
                .collect();
            let length: u32 = near
                .iter()
                .map(|i| {
                    if *side < 2 {
                        out.widgets[*i].w
                    } else {
                        out.widgets[*i].h
                    }
                })
                .sum();
            if near.is_empty() || length != if *side < 2 { h.w } else { h.h } {
                continue;
            }
            for i in near {
                let w = &mut out.widgets[i];
                match side {
                    0 => w.h += h.h,
                    1 => (w.y, w.h) = (h.y, w.h + h.h),
                    2 => w.w += h.w,
                    _ => (w.x, w.w) = (h.x, w.w + h.w),
                }
            }
            break;
        }
    }
    let mut i = 0;
    kept.sort_unstable();
    out.widgets.retain(|_| {
        i += 1;
        !gone(i - 1)
    });
    out
}

/// Lay out a page on a screen. `dots_height` is reserved at the bottom for the
/// page indicator.
pub fn layout_page(
    page: &Page,
    grid: Grid,
    gap: f32,
    screen: (f32, f32),
    insets: Insets,
    dots_height: f32,
) -> PageLayout {
    let orientation = Orientation::from_size(screen.0, screen.1);
    let inner = Rect::new(
        insets.left,
        insets.top,
        (screen.0 - insets.left - insets.right).max(0.0),
        (screen.1 - insets.top - insets.bottom).max(0.0),
    );
    let dots_height = dots_height.min(inner.h);
    let content = Rect::new(inner.x, inner.y, inner.w, inner.h - dots_height);
    let dots = Rect::new(inner.x, content.bottom(), inner.w, dots_height);
    let widgets = page
        .widgets
        .iter()
        .enumerate()
        .filter_map(|(index, w)| {
            grid_rect((w.x, w.y, w.w, w.h), grid, orientation, content, gap)
                .map(|rect| PlacedWidget { index, rect })
        })
        .collect();
    PageLayout {
        orientation,
        content,
        dots,
        widgets,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dot {
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    pub active: bool,
}

/// Page indicator dots, centred in `strip`. The active dot is slightly larger.
pub fn page_dots(count: usize, current: usize, strip: Rect) -> Vec<Dot> {
    if count < 2 {
        return Vec::new();
    }
    // The middle 40% belongs to navigation, with connection and page name on its sides.
    let pitch = (strip.w * 0.4 / count as f32).min(28.0);
    let r = (strip.h * 0.14).min(pitch / 5.9);
    let total = pitch * (count as f32 - 1.0);
    let start = strip.x + strip.w / 2.0 - total / 2.0;
    (0..count)
        .map(|i| Dot {
            cx: start + pitch * i as f32,
            cy: strip.y + strip.h / 2.0,
            radius: if i == current { r * 1.3 } else { r },
            active: i == current,
        })
        .collect()
}

/// Which dot a tap at `(x, y)` hits (generous touch target).
pub fn dot_hit(dots: &[Dot], strip: Rect, x: f32, y: f32) -> Option<usize> {
    if !strip.contains(x, y) {
        return None;
    }
    dots.iter()
        .enumerate()
        .map(|(i, d)| (i, (d.cx - x).abs()))
        .filter(|(_, dx)| *dx <= dots.get(1).map_or(0.0, |b| (b.cx - dots[0].cx) / 2.0))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustbox_protocol::Widget;

    fn widget(x: u32, y: u32, w: u32, h: u32) -> Widget {
        Widget {
            id: format!("w{x}{y}"),
            kind: "stat".into(),
            x,
            y,
            w,
            h,
            ..Widget::default()
        }
    }

    fn page(ws: Vec<Widget>) -> Page {
        Page {
            id: "p".into(),
            title: "P".into(),
            widgets: ws,
            ..Page::default()
        }
    }

    #[test]
    fn landscape_full_grid_fills_content() {
        let area = Rect::new(0.0, 0.0, 780.0, 360.0);
        let g = Grid { cols: 12, rows: 6 };
        let r = grid_rect((0, 0, 12, 6), g, Orientation::Landscape, area, 6.0).unwrap();
        assert_eq!(r, Rect::new(6.0, 6.0, 768.0, 348.0));
        let a = grid_rect((0, 0, 3, 2), g, Orientation::Landscape, area, 6.0).unwrap();
        let b = grid_rect((3, 0, 3, 2), g, Orientation::Landscape, area, 6.0).unwrap();
        assert!((b.x - a.right() - 6.0).abs() < 1e-3, "gutter is the gap");
        assert_eq!(a.y, b.y);
    }

    #[test]
    fn portrait_transposes() {
        let area = Rect::new(0.0, 0.0, 360.0, 780.0);
        let g = Grid { cols: 12, rows: 6 };
        let top_left = grid_rect((0, 0, 3, 2), g, Orientation::Portrait, area, 6.0).unwrap();
        let right_of_it = grid_rect((0, 2, 3, 2), g, Orientation::Portrait, area, 6.0).unwrap();
        // grid x advances downwards in portrait, grid y advances to the right
        assert!(right_of_it.x > top_left.x);
        assert_eq!(right_of_it.y, top_left.y);
        let full = grid_rect((0, 0, 12, 6), g, Orientation::Portrait, area, 6.0).unwrap();
        assert_eq!(full, Rect::new(6.0, 6.0, 348.0, 768.0));
    }

    #[test]
    fn invalid_cells_are_skipped() {
        let area = Rect::new(0.0, 0.0, 780.0, 360.0);
        let g = Grid::default();
        assert!(grid_rect((11, 0, 2, 1), g, Orientation::Landscape, area, 6.0).is_none());
        assert!(grid_rect((0, 0, 0, 1), g, Orientation::Landscape, area, 6.0).is_none());
        assert!(grid_rect(
            (0, 0, 1, 1),
            g,
            Orientation::Landscape,
            Rect::new(0.0, 0.0, 10.0, 10.0),
            6.0
        )
        .is_none());
        assert!(grid_rect(
            (0, 0, 1, 1),
            Grid { cols: 0, rows: 6 },
            Orientation::Landscape,
            area,
            6.0
        )
        .is_none());
    }

    #[test]
    fn layout_respects_insets_and_dots() {
        let p = page(vec![widget(0, 0, 12, 6)]);
        let l = layout_page(
            &p,
            Grid::default(),
            6.0,
            (800.0, 400.0),
            Insets {
                left: 40.0,
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
            },
            20.0,
        );
        assert_eq!(l.orientation, Orientation::Landscape);
        assert_eq!(l.content, Rect::new(40.0, 0.0, 760.0, 380.0));
        assert_eq!(l.dots, Rect::new(40.0, 380.0, 760.0, 20.0));
        assert_eq!(l.widgets.len(), 1);
        assert!(l.content.contains(l.widgets[0].rect.x, l.widgets[0].rect.y));
        assert!(l.widgets[0].rect.right() <= l.content.right());
        assert!(l.widgets[0].rect.bottom() <= l.content.bottom());
    }

    #[test]
    fn hit_testing() {
        let p = page(vec![
            widget(0, 0, 6, 6),
            widget(6, 0, 6, 6),
            widget(20, 0, 1, 1),
        ]);
        let l = layout_page(
            &p,
            Grid::default(),
            6.0,
            (780.0, 360.0),
            Insets::default(),
            0.0,
        );
        assert_eq!(l.widgets.len(), 2, "out-of-grid widget dropped");
        assert_eq!(l.hit_test(100.0, 100.0), Some(0));
        assert_eq!(l.hit_test(600.0, 100.0), Some(1));
        // the gutter between the two belongs to nobody
        let gutter_x = l.widgets[0].rect.right() + 3.0;
        assert_eq!(l.hit_test(gutter_x, 100.0), None);
        assert_eq!(l.hit_test(-1.0, -1.0), None);
        assert_eq!(l.hit_test(1000.0, 100.0), None);
    }

    #[test]
    fn dots_centered_and_hit() {
        let strip = Rect::new(0.0, 340.0, 780.0, 20.0);
        assert!(page_dots(1, 0, strip).is_empty());
        let d = page_dots(3, 1, strip);
        assert_eq!(d.len(), 3);
        assert!(d[1].active && !d[0].active);
        assert!((d[1].cx - 390.0).abs() < 1e-3);
        assert_eq!(dot_hit(&d, strip, d[2].cx + 1.0, 350.0), Some(2));
        assert_eq!(dot_hit(&d, strip, d[0].cx, 350.0), Some(0));
        assert_eq!(dot_hit(&d, strip, 10.0, 350.0), None);
        assert_eq!(dot_hit(&d, strip, d[0].cx, 100.0), None);
    }

    #[test]
    fn many_pages_stay_between_footer_actions() {
        let strip = Rect::new(4.0, 740.0, 352.0, 32.0);
        let dots = page_dots(34, 0, strip);
        for (i, d) in dots.iter().enumerate() {
            assert!(d.cx - d.radius * 2.2 > strip.x + strip.w * 0.3);
            assert!(d.cx + d.radius * 2.2 < strip.x + strip.w * 0.7);
            assert_eq!(dot_hit(&dots, strip, d.cx, d.cy), Some(i));
        }
    }

    #[test]
    fn inset_never_negative() {
        let r = Rect::new(0.0, 0.0, 4.0, 4.0).inset(10.0);
        assert_eq!((r.w, r.h), (0.0, 0.0));
    }

    #[test]
    fn hidden_widgets_give_their_cells_away() {
        use rustbox_protocol::Widget;
        let w = |id: &str, x, y, w, h, to: &str| Widget {
            id: id.into(),
            x,
            y,
            w,
            h,
            options: serde_json::json!({ "giveTo": to })
                .as_object()
                .cloned()
                .unwrap(),
            ..Widget::default()
        };
        // a | b over a wide c; d stands right of all three
        let page = Page {
            widgets: vec![
                w("a", 0, 0, 3, 2, ""),
                w("b", 3, 0, 3, 2, "right"),
                w("c", 0, 2, 6, 1, "auto"),
                w("d", 6, 0, 2, 3, "left"),
            ],
            ..Page::default()
        };
        let cells = |p: &Page| {
            p.widgets
                .iter()
                .map(|w| (w.id.clone(), w.x, w.y, w.w, w.h))
                .collect::<Vec<_>>()
        };
        let shown = give_away(&page, &[false, false, true, false]);
        assert_eq!(
            cells(&shown),
            [
                ("a".into(), 0, 0, 3, 3),
                ("b".into(), 3, 0, 3, 3),
                ("d".into(), 6, 0, 2, 3)
            ],
            "both above share it"
        );
        let shown = give_away(&page, &[true, false, false, false]);
        assert_eq!(
            cells(&shown)[0],
            ("b".into(), 0, 0, 6, 2),
            "nothing above or below fits: the one beside"
        );
        let shown = give_away(&page, &[false, true, false, false]);
        assert_eq!(
            cells(&shown)[0],
            ("a".into(), 0, 0, 3, 2),
            "d is higher than b: the place stays empty"
        );
        assert_eq!(cells(&give_away(&page, &[false; 4])), cells(&page));
    }
}
