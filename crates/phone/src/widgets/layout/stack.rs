//! `stack` (Smart Stack): several widgets share one slot. A vertical swipe, a tap on the dots or
//! the rotation timer moves to the next one; taps elsewhere go to the visible child.
//!
//! Children are normal widgets created from their own registry, drawn into the stack rectangle
//! (the stack's card is already painted). Their user data lives inside the stack's own document
//! under the child id; their actions are addressed to `<stack id>.<index>`.

use macroquad::prelude::Vec2;
use rustbox_protocol::{stack_children, Widget};
use serde_json::{Map, Value};

use super::logic::{content_rect, dot_centers, dot_hit, ease, rotation_due, step};
use crate::core::layout::Rect;
use crate::core::manager::WidgetData;
use crate::ui::pace;
use crate::ui::shapes::circle;
use crate::ui::text::Weight;
use crate::widgets::{
    Action, Bell, DrawCtx, Placeholder, SwipeDir, TapCtx, WidgetImpl, WidgetRegistry, WidgetView,
};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("stack", || Box::<Stack>::default());
}

const TRANSITION: f64 = 0.32;

struct Kid {
    id: String,
    kind: String,
    imp: Box<dyn WidgetImpl>,
}

#[derive(Default)]
struct Stack {
    registry: Option<WidgetRegistry>,
    kids: Vec<Kid>,
    index: usize,
    /// When the visible child last changed (rotation timer).
    last_switch: Option<f64>,
    /// `(previous index, start time, +1 = moved forward)` of a running transition.
    anim: Option<(usize, f64, f32)>,
}

/// A child's view of the world: the parent's, with the child as the widget and its slice of data.
fn child_view<'a>(
    p: &'a WidgetView,
    child: &'a Widget,
    data: Option<&'a WidgetData>,
) -> WidgetView<'a> {
    WidgetView {
        page: p.page,
        widget: child,
        state: p.state,
        feeds: p.feeds,
        data,
        theme: p.theme,
        pal: p.pal,
        history: p.history,
        now: p.now,
        time: p.time,
    }
}

fn child_data(p: &WidgetView, child: &Widget) -> Option<WidgetData> {
    let d = p.data?;
    Some(WidgetData {
        rev: d.rev,
        data: d.data.get(&child.id)?.clone(),
    })
}

impl Stack {
    /// Make `self.kids` match the enabled children of the configured stack.
    fn sync(&mut self, children: &[Widget]) {
        let registry = self.registry.get_or_insert_with(WidgetRegistry::with_all);
        let same = self.kids.len() == children.len()
            && self
                .kids
                .iter()
                .zip(children)
                .all(|(k, c)| k.id == c.id && k.kind == c.kind);
        if !same {
            let mut old: Vec<Kid> = std::mem::take(&mut self.kids);
            self.kids = children
                .iter()
                .map(|c| {
                    match old.iter().position(|k| k.id == c.id && k.kind == c.kind) {
                        Some(i) => old.swap_remove(i),
                        None => Kid {
                            id: c.id.clone(),
                            kind: c.kind.clone(),
                            imp: registry.create(&c.kind).unwrap_or_else(|| {
                                Box::new(Placeholder {
                                    kind: c.kind.clone(),
                                })
                            }),
                        },
                    }
                })
                .collect();
        }
        if self.index >= self.kids.len() {
            self.index = 0;
            self.anim = None;
        }
    }

    fn goto(&mut self, to: usize, forward: bool, now: f64) {
        if to == self.index || to >= self.kids.len() {
            return;
        }
        self.anim = Some((self.index, now, if forward { 1.0 } else { -1.0 }));
        self.index = to;
        self.last_switch = Some(now);
    }

    fn move_by(&mut self, delta: i32, now: f64) {
        let to = step(self.index, self.kids.len(), delta);
        self.goto(to, delta > 0, now);
    }
}

fn children_of(w: &WidgetView) -> Vec<Widget> {
    stack_children(w.widget)
        .into_iter()
        .filter(|c| c.kind != "stack")
        .collect()
}

impl WidgetImpl for Stack {
    /// The first child that calls; one that insists comes to the front.
    fn bell(&mut self, w: &WidgetView) -> Option<Bell> {
        let children = children_of(w);
        self.sync(&children);
        for (i, child) in children.iter().enumerate() {
            let data = child_data(w, child);
            let bell = self.kids[i].imp.bell(&child_view(w, child, data.as_ref()));
            if let Some(b) = bell {
                if b.insist {
                    self.goto(i, true, w.time);
                    self.last_switch = Some(w.time); // no rotation meanwhile
                }
                return Some(b);
            }
        }
        None
    }

    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let children = children_of(w);
        self.sync(&children);
        let n = self.kids.len();
        if n == 0 {
            let r = cx.inner(rect);
            cx.fonts.draw_fit(
                "Smart Stack: no active widgets",
                r.x + r.w / 2.0,
                r.y + r.h / 2.0,
                15.0,
                r.w,
                0.5,
                Weight::Regular,
                cx.muted(),
            );
            return;
        }
        let last = *self.last_switch.get_or_insert(w.time);
        if self.anim.is_none() && rotation_due(w.time, last, w.opt_f64("interval", 10.0), n) {
            self.move_by(1, w.time);
        }
        let dots = w.opt_bool("showDots", true);
        let area = content_rect(rect, dots, n);
        let mut run = |kid: &mut Kid, child: &Widget, at: Rect| {
            let data = child_data(w, child);
            let _scope = crate::ui::empty::enter(&child.kind, at);
            kid.imp
                .draw(cx, at, &child_view(w, child, data.as_ref()));
        };
        match self.anim {
            Some((from, start, dir)) if w.time - start < TRANSITION && from < n => {
                pace::want(60.0);
                let t = ease(w.time, start, TRANSITION);
                let (old_y, new_y) = (-dir * area.h * t, dir * area.h * (1.0 - t));
                let old = Rect::new(area.x, area.y + old_y, area.w, area.h);
                let new = Rect::new(area.x, area.y + new_y, area.w, area.h);
                run(&mut self.kids[from], &children[from], old);
                run(&mut self.kids[self.index], &children[self.index], new);
            }
            _ => {
                self.anim = None;
                run(&mut self.kids[self.index], &children[self.index], area);
            }
        }
        if dots && n > 1 {
            for (i, (x, y)) in dot_centers(rect, n).into_iter().enumerate() {
                if i == self.index {
                    circle(x, y, 3.8, cx.accent());
                } else {
                    circle(x, y, 2.6, cx.track());
                }
            }
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        let w = cx.view;
        let children = children_of(w);
        self.sync(&children);
        let n = self.kids.len();
        if n == 0 {
            return None;
        }
        let dots = w.opt_bool("showDots", true);
        if dots {
            if let Some(i) = dot_hit(rect, n, pos.x, pos.y) {
                self.goto(i, i > self.index, w.time);
                return None;
            }
        }
        self.last_switch = Some(w.time);
        let area = content_rect(rect, dots, n);
        let child = &children[self.index];
        let data = child_data(w, child);
        let view = child_view(w, child, data.as_ref());
        let mut inner = TapCtx::new(&view);
        let action = self.kids[self.index].imp.on_tap(&mut inner, area, pos);
        forward(cx, inner, child, action)
    }

    fn on_long_press(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        let w = cx.view;
        let children = children_of(w);
        self.sync(&children);
        let n = self.kids.len();
        if n == 0 {
            return None;
        }
        let area = content_rect(rect, w.opt_bool("showDots", true), n);
        let child = &children[self.index];
        let data = child_data(w, child);
        let view = child_view(w, child, data.as_ref());
        let mut inner = TapCtx::new(&view);
        let action = self.kids[self.index]
            .imp
            .on_long_press(&mut inner, area, pos);
        forward(cx, inner, child, action)
    }

    fn on_swipe(
        &mut self,
        cx: &mut TapCtx,
        _rect: Rect,
        _pos: Vec2,
        dir: SwipeDir,
    ) -> Option<Action> {
        let children = children_of(cx.view);
        self.sync(&children);
        // finger up reveals the next widget, finger down the previous one
        let delta = if dir == SwipeDir::Up { 1 } else { -1 };
        self.move_by(delta, cx.view.time);
        None
    }
}

/// Hand a child's toasts, data write, page switch and action to the stack's own context.
fn forward(
    cx: &mut TapCtx,
    inner: TapCtx,
    child: &Widget,
    action: Option<Action>,
) -> Option<Action> {
    let (toasts, data_write, goto) = (inner.toasts, inner.data_write, inner.goto_page);
    for t in toasts {
        cx.toast(t);
    }
    if let Some(id) = goto {
        cx.goto_page(id);
    }
    if let Some(doc) = data_write {
        let mut all: Map<String, Value> = cx
            .view
            .data
            .and_then(|d| d.data.as_object().cloned())
            .unwrap_or_default();
        all.insert(child.id.clone(), doc);
        cx.put_data(Value::Object(all));
    }
    action.map(|a| {
        let target = a.target.clone().unwrap_or_else(|| child.id.clone());
        a.to_widget(target)
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use macroquad::prelude::vec2;
    use rustbox_protocol::Theme;
    use serde_json::json;

    use super::*;
    use crate::core::model::{ClockTime, Histories, Palette};
    use crate::widgets::{Press, WidgetHost};

    struct Fixture {
        host: WidgetHost,
        theme: Theme,
        feeds: HashMap<String, rustbox_protocol::FeedEvent>,
        hist: Histories,
        widget: Widget,
    }

    impl Fixture {
        fn new(options: Value) -> Self {
            Fixture {
                host: WidgetHost::new(WidgetRegistry::with_all()),
                theme: Theme::default(),
                feeds: HashMap::new(),
                hist: Histories::default(),
                widget: Widget {
                    id: "s".into(),
                    kind: "stack".into(),
                    options: options.as_object().unwrap().clone(),
                    ..Widget::default()
                },
            }
        }
        fn press(&mut self, p: Press, x: f32, y: f32, data: Option<&WidgetData>) -> crate::widgets::TapOutcome {
            let view = WidgetView {
                page: "home",
                widget: &self.widget,
                state: None,
                feeds: &self.feeds,
                data,
                theme: &self.theme,
                pal: Palette::from_theme(&self.theme),
                history: &self.hist,
                now: ClockTime::now(),
                time: 1.0,
            };
            self.host
                .press(p, Rect::new(0.0, 0.0, 300.0, 200.0), vec2(x, y), &view)
        }
    }

    fn two_demo() -> Value {
        json!({"widgets": [
            {"type": "demo-counter", "enabled": false},
            {"type": "clock"},
            {"type": "demo-counter"},
        ]})
    }

    #[test]
    fn swipes_and_dots_choose_the_child_and_taps_reach_it() {
        let mut f = Fixture::new(two_demo());
        // visible child is the clock (index 1 of the config, first enabled): taps do nothing
        assert!(f.press(Press::Tap, 100.0, 100.0, None).action.is_none());
        // swipe up -> next enabled child: the demo counter, whose tap becomes an action
        // addressed to the child id (config index 2)
        f.press(Press::Swipe(SwipeDir::Up), 100.0, 100.0, None);
        let a = f.press(Press::Tap, 100.0, 100.0, None).action.unwrap();
        assert_eq!((a.widget.as_str(), a.action.as_str()), ("s.2", "demo.bump"));
        // swipe down goes back (wraps), dots jump directly
        f.press(Press::Swipe(SwipeDir::Down), 100.0, 100.0, None);
        assert!(f.press(Press::Tap, 100.0, 100.0, None).action.is_none());
        let dots = dot_centers(Rect::new(0.0, 0.0, 300.0, 200.0), 2);
        f.press(Press::Tap, dots[1].0, dots[1].1, None);
        assert!(f.press(Press::Tap, 100.0, 100.0, None).action.is_some());
    }

    #[test]
    fn empty_and_nested_stacks_are_safe() {
        let mut f = Fixture::new(json!({"widgets": [{"type": "stack"}, {"nope": 1}]}));
        let out = f.press(Press::Tap, 10.0, 10.0, None);
        assert_eq!(out, crate::widgets::TapOutcome::default());
        f.press(Press::Swipe(SwipeDir::Up), 10.0, 10.0, None);
    }

    #[test]
    fn child_data_goes_into_the_stack_document() {
        /// Reads its slice of the data and writes `{seen, n}` back, then asks for an action.
        struct Writer;
        impl WidgetImpl for Writer {
            fn draw(&mut self, _: &mut DrawCtx, _: Rect, _: &WidgetView) {}
            fn on_tap(&mut self, cx: &mut TapCtx, _: Rect, _: Vec2) -> Option<Action> {
                let seen = cx.view.data.map(|d| d.data.clone());
                cx.put_data(json!({"seen": seen}));
                cx.goto_page("other");
                Some(Action::new("demo.bump"))
            }
        }
        let mut reg = WidgetRegistry::new();
        reg.register("x", || Box::new(Writer));
        let mut stack = Stack {
            registry: Some(reg),
            ..Stack::default()
        };
        let f = Fixture::new(json!({"widgets": [{"type": "x"}]}));
        let existing = WidgetData {
            rev: 4,
            data: json!({"s.0": {"count": 2}, "other": 1}),
        };
        let view = WidgetView {
            page: "home",
            widget: &f.widget,
            state: None,
            feeds: &f.feeds,
            data: Some(&existing),
            theme: &f.theme,
            pal: Palette::from_theme(&f.theme),
            history: &f.hist,
            now: ClockTime::now(),
            time: 1.0,
        };
        let mut cx = TapCtx::new(&view);
        let a = stack
            .on_tap(&mut cx, Rect::new(0.0, 0.0, 300.0, 200.0), vec2(50.0, 50.0))
            .unwrap();
        assert_eq!(a.target.as_deref(), Some("s.0"));
        assert_eq!(cx.goto_page.as_deref(), Some("other"));
        let doc = cx.data_write.unwrap();
        assert_eq!(doc["other"], 1, "sibling data is preserved");
        assert_eq!(doc["s.0"]["seen"]["count"], 2, "child saw only its own slice");
    }
}
