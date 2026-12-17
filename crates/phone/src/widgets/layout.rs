//! Widget group "layout": `stack` (Smart Stack) and `pagebuttons`. Catalogue:
//! `crates/protocol/catalogue/layout.json`. Pure logic (rotation, dots, button grid, page
//! filtering) is in `layout/logic.rs` and unit-tested without a GL context.

#[path = "layout/logic.rs"]
pub mod logic;
#[path = "layout/pagebuttons.rs"]
mod pagebuttons;
#[path = "layout/stack.rs"]
mod stack;

use std::cell::RefCell;

use rustbox_protocol::Page;

use super::WidgetRegistry;

pub fn register(reg: &mut WidgetRegistry) {
    stack::register(reg);
    pagebuttons::register(reg);
}

/// The pages of the panel as `(id, title)` plus the index of the current one. The shell sets it
/// once per frame ([`set_page_context`]) because a widget view does not carry the page list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageContext {
    pub pages: Vec<(String, String)>,
    pub current: usize,
}

thread_local! {
    static PAGES: RefCell<PageContext> = RefCell::new(PageContext::default());
}

/// Publish the page list and the current index for `pagebuttons`.
pub fn set_page_context(pages: &[Page], current: usize) {
    PAGES.with(|p| {
        let mut p = p.borrow_mut();
        let next: Vec<(String, String)> = pages
            .iter()
            .map(|pg| (pg.id.clone(), pg.title.clone()))
            .collect();
        if p.pages != next {
            p.pages = next;
        }
        p.current = current;
    });
}

/// Copy of the last published page context.
pub fn page_context() -> PageContext {
    PAGES.with(|p| p.borrow().clone())
}
