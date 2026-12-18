//! Group "deck-streaming" (Control Deck): `obs-camera`, `obs-mixer`, `obs-recording`, `obs-replay`,
//! `obs-scenes`, `obs-sources`, `obs-transition`, `meeting-controls`, `meeting-profile`,
//! `meeting-status`, `meeting-timer`, `discord-controls`, `presentation`, `focus-profile`.
//! Catalogue: `crates/protocol/catalogue/deck-streaming.json`.
//!
//! The OBS connection is the obs-websocket 5 client of `computer_apps::obs`; Discord reuses the
//! `discord` feed and `discord.control` action of `computer_apps` (one worker per credential pair);
//! `meeting-status` reads the `onair` and `obs` feeds of `computer_apps`.
//!
//! | feed | interval | data |
//! |---|---|---|
//! | `obsdeck:<url>\|<password secret>\|<section>` | 2 s | `connected, error, version` plus by section: `mixer` `{inputs: [{name, muted, db}]}`, `scenes` `{scene, scenes}`, `sources` `{scene, sources: [{id, name, enabled}]}`, `recording` `{streaming, stream_ms, recording, paused, record_ms}`, `replay` / `camera` `{available, active}`, `transition` `{transitions, transition, duration, fixed}` |
//! | `meetingtimer:<timer id>` | 1 s | `{timer_id, elapsed_ms, running}` (persisted in `meeting-timers.json`) |
//!
//! Actions (every handler reads the widget's options from the current config and needs its `control`
//! option): `obsdeck.control {op: mute|volume|scene|source|record|pause|stream|replay|save|transition|duration|camera, ...}`,
//! `meeting.key {slot}`, `presentation.control {op}`, `profile.run {name}`, `meetingtimer.toggle`,
//! `meetingtimer.reset`. Keystrokes need Windows (`SendInput`); elsewhere they answer "unsupported".

use std::sync::Arc;

use crate::platform::Registry;

#[path = "deck_streaming/keys.rs"]
mod keys;
#[path = "deck_streaming/meeting.rs"]
mod meeting;
#[path = "deck_streaming/obsdeck.rs"]
mod obsdeck;
#[path = "deck_streaming/profiles.rs"]
mod profiles;

pub fn register(reg: &mut Registry) {
    reg.register_provider(Box::new(obsdeck::ObsDeckFeed));
    reg.register_action_handler(Box::new(obsdeck::ObsDeckActions));

    let desktop = keys::system();
    reg.register_action_handler(Box::new(meeting::MeetingActions(desktop.clone())));
    reg.register_action_handler(Box::new(profiles::ProfileActions(desktop)));

    let timers = Arc::new(meeting::Timers::default());
    reg.register_provider(Box::new(meeting::TimerFeed(timers.clone())));
    reg.register_action_handler(Box::new(meeting::TimerActions(timers)));
}
