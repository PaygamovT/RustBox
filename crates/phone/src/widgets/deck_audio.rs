//! Widget group "deck-audio" (Control Deck): audio mixer, application / device volume, balance,
//! microphone, push to talk, emergency mute, mics off, equalizer, device and profile selection,
//! ducking, meters, routing list, external mixer detection, listen card and brightness.
//!
//! Feeds and actions are documented in `crates/agent/src/providers/deck_audio.rs`. Faders and push
//! to talk read the pointer themselves while they hold the drag capture of the media-input group
//! (`widgets::media_input::capture`); the pure logic lives in `deck_audio/model.rs`.

#![allow(clippy::too_many_arguments)]

#[path = "deck_audio/faders.rs"]
mod faders;
#[path = "deck_audio/kit.rs"]
mod kit;
#[path = "deck_audio/lists.rs"]
mod lists;
#[path = "deck_audio/model.rs"]
pub mod model;
#[path = "deck_audio/panels.rs"]
mod panels;

use super::WidgetRegistry;

pub fn register(reg: &mut WidgetRegistry) {
    faders::register(reg);
    lists::register(reg);
    panels::register(reg);
}
