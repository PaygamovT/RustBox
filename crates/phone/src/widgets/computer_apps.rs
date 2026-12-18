//! Widget group "computer-apps" (Computer): `dictate`, `discord`, `discord-bar`, `discord-chat`,
//! `discord-pings`, `games`, `obs`, `onair`, `rules`, `steam`, `steam-activity`, `steam-library`.
//!
//! Feeds and actions are documented in `crates/agent/src/providers/computer_apps.rs`; the
//! catalogue is `crates/protocol/catalogue/computer-apps.json`. Pure logic (ordering, timers,
//! ticker) lives in `computer_apps/logic.rs` and is unit tested.

#![allow(clippy::too_many_arguments)]

#[path = "computer_apps/common.rs"]
pub(crate) mod common;
#[path = "computer_apps/discord.rs"]
mod discord;
#[path = "computer_apps/dictate.rs"]
mod dictate;
#[path = "computer_apps/logic.rs"]
pub mod logic;
#[path = "computer_apps/obs.rs"]
mod obs;
#[path = "computer_apps/status.rs"]
mod status;
#[path = "computer_apps/steam.rs"]
mod steam;

use super::WidgetRegistry;

pub fn register(reg: &mut WidgetRegistry) {
    discord::register(reg);
    obs::register(reg);
    steam::register(reg);
    status::register(reg);
    dictate::register(reg);
}
