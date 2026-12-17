//! Drag capture and the action outbox of the media-input widgets.
//!
//! The shell only forwards taps to widgets. Sliders and the trackpad need the whole drag, so a
//! widget calls [`begin`] when a press starts inside it: the shell then stops turning the touch
//! into a page swipe / long press (see `ui/mod.rs`). The widget reads the pointer itself while
//! captured, calls [`end`] on release and queues actions with [`push`]; the shell sends them
//! once per frame ([`take_actions`]).

use std::sync::Mutex;

use rustbox_protocol::ActionRequest;
use serde_json::Value;

#[derive(Default)]
struct State {
    active: bool,
    out: Vec<ActionRequest>,
}

static STATE: Mutex<State> = Mutex::new(State {
    active: false,
    out: Vec::new(),
});

fn lock() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Is a widget capturing the pointer?
pub fn active() -> bool {
    lock().active
}

pub fn begin() {
    lock().active = true;
}

pub fn end() {
    lock().active = false;
}

/// Queue an action for the shell.
pub fn push(page: &str, widget: &str, action: &str, args: Value) {
    let mut s = lock();
    if s.out.len() < 64 {
        s.out.push(ActionRequest {
            page: page.to_string(),
            widget: widget.to_string(),
            action: action.to_string(),
            args,
        });
    }
}

pub fn take_actions() -> Vec<ActionRequest> {
    std::mem::take(&mut lock().out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outbox_and_capture_flag() {
        begin();
        assert!(active());
        end();
        assert!(!active());
        push("p", "w", "a.b", Value::Null);
        let v = take_actions();
        assert_eq!(v.len(), 1);
        assert!(take_actions().is_empty());
    }
}
