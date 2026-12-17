//! Widget group "media-input" (Computer): `media`, `lyrics`, `volume`, `spectrum`, `shortcuts`,
//! `button`, `trackpad`, `clipboard`, `command`, `app-console`.
//!
//! Feeds and actions are documented in `crates/agent/src/providers/media_input.rs`. Sliders and the
//! trackpad read the pointer themselves while they hold the drag capture ([`capture`]); the pure
//! logic lives in `media_input/model.rs`.

#![allow(clippy::too_many_arguments)]

#[path = "media_input/capture.rs"]
pub mod capture;
#[path = "media_input/draw.rs"]
mod draw;
#[path = "media_input/input.rs"]
mod input;
#[path = "media_input/media.rs"]
mod media;
#[path = "media_input/model.rs"]
pub mod model;

use super::WidgetRegistry;

pub fn register(reg: &mut WidgetRegistry) {
    media::register(reg);
    input::register(reg);
}
