//! Tells the UI that something it shows has changed. The panel is drawn on demand
//! (`ui/pace.rs`), so new data has to ask for a frame.

use std::sync::OnceLock;

static HOOK: OnceLock<fn()> = OnceLock::new();

/// Register the UI (once per process).
pub fn on_change(f: fn()) {
    let _ = HOOK.set(f);
}

/// New data for the screen.
pub fn changed() {
    if let Some(f) = HOOK.get() {
        f();
    }
}
