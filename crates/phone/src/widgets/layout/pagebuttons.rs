//! `pagebuttons`: a button per page; tapping one opens that page, the current page is highlighted.

use macroquad::prelude::Vec2;

use super::logic::{button_label, button_rects, visible_pages};
use super::{page_context, PageContext};
use crate::core::layout::Rect;
use crate::ui::shapes::rounded_rect;
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("pagebuttons", || Box::new(PageButtons));
}

struct PageButtons;

fn strings(w: &WidgetView, key: &str) -> Vec<String> {
    w.options()
        .get(key)
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Title strip height and the area left for the buttons.
fn split(rect: Rect, has_title: bool, pad: f32) -> (f32, Rect) {
    let title_h = if has_title { 22.0 } else { 0.0 };
    (
        title_h,
        Rect::new(
            rect.x + pad,
            rect.y + pad + title_h,
            rect.w - 2.0 * pad,
            rect.h - 2.0 * pad - title_h,
        ),
    )
}

/// `(page index, button rect)` for every visible page.
fn buttons(w: &WidgetView, rect: Rect, ctx: &PageContext) -> (f32, Vec<(usize, Rect)>) {
    let has_title = w.opt_str("title").is_some_and(|t| !t.trim().is_empty());
    let (title_h, area) = split(rect, has_title, 8.0);
    let shown = visible_pages(&ctx.pages, &strings(w, "ids"));
    let rects = button_rects(area, shown.len(), 6.0);
    (title_h, shown.into_iter().zip(rects).collect())
}

impl WidgetImpl for PageButtons {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let ctx = page_context();
        let (title_h, list) = buttons(w, rect, &ctx);
        if let Some(t) = w.opt_str("title").filter(|t| !t.trim().is_empty()) {
            cx.fonts.draw_aligned(
                t,
                rect.x + 10.0,
                rect.y + 8.0 + 13.0,
                rect.w - 20.0,
                13.0,
                Align::Left,
                Weight::Bold,
                cx.muted(),
            );
        }
        let _ = title_h;
        if list.is_empty() {
            cx.fonts.draw_fit(
                "No pages",
                rect.x + rect.w / 2.0,
                rect.y + rect.h / 2.0,
                14.0,
                rect.w - 16.0,
                0.5,
                Weight::Regular,
                cx.muted(),
            );
            return;
        }
        let labels = strings(w, "labels");
        for (i, r) in list {
            let active = i == ctx.current;
            let fill = if active { cx.accent() } else { cx.track() };
            rounded_rect(r, (cx.radius * 0.6).min(r.h / 2.0), fill);
            let text = button_label(&ctx.pages[i], &labels);
            let size = (r.h * 0.38).clamp(11.0, 20.0);
            let col = if active {
                crate::ui::shapes::color(w.pal.bg)
            } else {
                cx.fg()
            };
            let weight = if active { Weight::Bold } else { Weight::Regular };
            let pad = (r.w * 0.12).clamp(2.0, 6.0);
            let mut size = cx.fonts.fit_size(&text, size, r.w - 2.0 * pad, weight).max(10.0);
            let narrow = r.w < 40.0 && cx.fonts.width(&text, size, weight) > r.w - 2.0 * pad;
            let text = if narrow { (i + 1).to_string() } else { text };
            if narrow {
                size = (r.h * 0.6).clamp(9.0, 16.0);
            }
            cx.fonts.draw_aligned(
                &text,
                r.x + pad,
                r.y + r.h / 2.0 + size * 0.35,
                r.w - 2.0 * pad,
                size,
                Align::Center,
                weight,
                col,
            );
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        let ctx = page_context();
        let (_, list) = buttons(cx.view, rect, &ctx);
        let (i, _) = list.into_iter().find(|(_, r)| r.contains(pos.x, pos.y))?;
        cx.goto_page(ctx.pages[i].0.clone());
        None
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use macroquad::prelude::vec2;
    use rustbox_protocol::{Page, Theme, Widget};
    use serde_json::json;

    use super::*;
    use crate::core::model::{ClockTime, Histories, Palette};
    use crate::widgets::{Press, WidgetHost};

    #[test]
    fn tapping_a_button_switches_to_its_page() {
        let pages: Vec<Page> = ["home", "sys", "fun"]
            .iter()
            .map(|id| Page {
                id: (*id).into(),
                title: id.to_uppercase(),
                ..Page::default()
            })
            .collect();
        super::super::set_page_context(&pages, 0);
        let mut host = WidgetHost::new(WidgetRegistry::with_all());
        let theme = Theme::default();
        let (feeds, hist) = (HashMap::new(), Histories::default());
        let widget = Widget {
            id: "pb".into(),
            kind: "pagebuttons".into(),
            options: json!({"ids": ["home", "fun"]}).as_object().unwrap().clone(),
            ..Widget::default()
        };
        let view = WidgetView {
            page: "home",
            widget: &widget,
            state: None,
            feeds: &feeds,
            data: None,
            theme: &theme,
            pal: Palette::from_theme(&theme),
            history: &hist,
            now: ClockTime::now(),
            time: 0.0,
        };
        let rect = Rect::new(0.0, 0.0, 400.0, 100.0);
        // two buttons side by side: the right one is "fun"
        let out = host.press(Press::Tap, rect, vec2(350.0, 50.0), &view);
        assert_eq!(out.goto_page.as_deref(), Some("fun"));
        let out = host.press(Press::Tap, rect, vec2(60.0, 50.0), &view);
        assert_eq!(out.goto_page.as_deref(), Some("home"));
        // the gap between the buttons and the outer padding do nothing
        let out = host.press(Press::Tap, rect, vec2(2.0, 2.0), &view);
        assert_eq!(out.goto_page, None);
    }
}
