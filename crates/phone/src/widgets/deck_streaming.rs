//! Widget group "deck-streaming" (Control Deck): `obs-camera`, `obs-mixer`, `obs-recording`,
//! `obs-replay`, `obs-scenes`, `obs-sources`, `obs-transition`, `meeting-controls`,
//! `meeting-profile`, `meeting-status`, `meeting-timer`, `discord-controls`, `presentation`,
//! `focus-profile`.
//!
//! Feeds and actions: `crates/agent/src/providers/deck_streaming.rs`; catalogue:
//! `crates/protocol/catalogue/deck-streaming.json`. Pure logic and the tap pad (hit areas,
//! two-tap confirmation, button flash) are in `deck_streaming/calc.rs` with unit tests.

#![allow(clippy::too_many_arguments)]

#[path = "deck_streaming/calc.rs"]
pub mod calc;
#[path = "deck_streaming/meeting.rs"]
mod meeting;
#[path = "deck_streaming/obs.rs"]
mod obs;
#[path = "deck_streaming/ui.rs"]
mod ui;

use super::WidgetRegistry;

pub fn register(reg: &mut WidgetRegistry) {
    obs::register(reg);
    meeting::register(reg);
}
