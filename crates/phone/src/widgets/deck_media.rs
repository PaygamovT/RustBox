//! Widget group "deck media" (Control Deck): `media-sources`, `media-remote`, `media-seek`,
//! `media-modes`, `media-sleep`, `media-favorites`, `media-queue`, `spotify-library`, `playlists`,
//! `plex-queue`, `plex-playlists`, `phone-queue`, `soundboard`, `radio`. Catalogue:
//! `crates/protocol/catalogue/deck-media.json`; agent feeds and actions:
//! `crates/agent/src/providers/deck_media.rs`. Tokens never reach the phone: the widgets only show
//! feed data and send the actions their catalogue entry declares.

#![allow(clippy::too_many_arguments)]

#[path = "deck_media/audio.rs"]
mod audio;
#[path = "deck_media/common.rs"]
mod common;
#[path = "deck_media/media.rs"]
mod media;
#[path = "deck_media/plex.rs"]
mod plex;
#[path = "deck_media/spotify.rs"]
mod spotify;

use super::WidgetRegistry;

pub fn register(reg: &mut WidgetRegistry) {
    media::register(reg);
    spotify::register(reg);
    plex::register(reg);
    audio::register(reg);
}
