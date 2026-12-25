//! The `time` widget group: clock, analog, worldclock, wordclock, calendar, agenda, nextup,
//! progress, countdown, prayer-times, pomodoro, focushistory, timer, stopwatch, alarm and
//! water-intake. Pure logic is in `time/clockmath.rs`, `time/pomo.rs`, `time/prayer.rs`,
//! `time/logic.rs` (unit-tested without a GL context); drawing is in the other files.
//!
//! `clock` replaces the MVP one registered by `core` (groups register in file-name order).

// drawing helpers take (ctx, text, geometry, colours) like the rest of the UI toolkit
#![allow(clippy::too_many_arguments)]

#[path = "time/clockmath.rs"]
pub mod clockmath;
#[path = "time/clocks.rs"]
mod clocks;
#[path = "time/logic.rs"]
pub mod logic;
#[path = "time/planners.rs"]
mod planners;
#[path = "time/pomo.rs"]
pub mod pomo;
#[path = "time/prayer.rs"]
pub mod prayer;
#[path = "time/prayer_view.rs"]
mod prayer_view;
#[path = "time/timers.rs"]
mod timers;
#[path = "time/ui.rs"]
mod ui;

use super::WidgetRegistry;

pub fn register(reg: &mut WidgetRegistry) {
    clocks::register(reg);
    planners::register(reg);
    prayer_view::register(reg);
    timers::register(reg);
}
