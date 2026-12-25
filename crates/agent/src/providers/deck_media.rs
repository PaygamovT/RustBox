//! Group "deck-media" (Control Deck category): media-sources, media-remote, media-seek, media-modes,
//! media-sleep, media-favorites, media-queue, spotify-library, playlists, plex-queue, plex-playlists,
//! soundboard, radio and phone-queue. Windows-first: on other systems the SMTC / audio parts answer
//! `{"supported": false}` or an error, the Spotify and Plex parts are plain web calls and work everywhere.
//!
//! | feed | interval | data |
//! |---|---|---|
//! | `dmedia` | 1 s | `{supported, selected, sessions: [{id, app, title, artist, album, status, pos_ms, dur_ms, can_*, shuffle, repeat, current}]}` |
//! | `dmedia-sleep` | 1 s | `{supported, active, remaining_s, total_s, player, fading}` |
//! | `spotify-queue:<token>\|<client>\|<covers>` | 5 s | `{connected, playing, is_playing, device, queue: [track], covers: {track id: base64 jpeg}}` |
//! | `spotify-lib:<token>\|<client>\|<covers>` | 15 s | `{connected, playlists: [{id, name, total}], open: {id, name, tracks}\|null, covers}` |
//! | `spotify-now:<token>\|<client>` | 5 s | `{connected, track, saved, is_playing, context}` |
//! | `plex-queue:<url>\|<token>\|<player>` | 4 s | `{connected, player, state, now, queue: [{id, title, artist, dur_ms, current}]}` |
//! | `plex-playlists:<url>\|<token>\|<player>` | 30 s | `{connected, player, players, playlists: [{id, title, count, dur_ms}]}` |
//! | `soundboard:<folder>` | 5 s | `{supported, folder, sounds: [{name, file}], playing}` |
//! | `radio` | 1 s | `{supported, playing, status, error}` |
//!
//! Actions (declared by the widgets; each handler re-reads the widget's options from the current
//! config and checks that the widget type may use it): `dmedia.select|control|seek|mode|sleep`,
//! `spotify.open|play|control|playlist|save`, `plex.play|playlist`, `sound.play|stop`, `radio.play|stop`.
//!
//! Safety: tokens (Spotify refresh/access token, Plex token) are read from the `SecretStore` by name and
//! are only sent to the Spotify API / the Plex server the user named; they never appear in feeds,
//! errors or logs. Soundboard files must lie inside the configured folder, radio streams must be one
//! of the configured stations, targets pass the web-accounts address guard, writes are rate limited.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

#[path = "deck_media/appvol.rs"]
mod appvol;
#[path = "deck_media/audio.rs"]
mod audio;
#[path = "deck_media/http.rs"]
mod http;
#[path = "deck_media/media.rs"]
mod media;
#[path = "deck_media/plex.rs"]
mod plex;
#[path = "deck_media/radio.rs"]
mod radio;
#[path = "deck_media/sessions.rs"]
mod sessions;
#[path = "deck_media/sleep.rs"]
mod sleep;
#[path = "deck_media/soundboard.rs"]
mod soundboard;
#[path = "deck_media/spotify.rs"]
mod spotify;

pub(crate) const SUPPORTED: bool = cfg!(windows);

pub(crate) fn unsupported() -> Value {
    json!({ "supported": false })
}

pub(crate) fn opt_str<'a>(w: &'a Widget, key: &str) -> &'a str {
    w.options.get(key).and_then(Value::as_str).unwrap_or("").trim()
}

pub(crate) fn opt_bool(w: &Widget, key: &str, default: bool) -> bool {
    w.options.get(key).and_then(Value::as_bool).unwrap_or(default)
}

pub(crate) fn opt_f64(w: &Widget, key: &str, default: f64) -> f64 {
    w.options.get(key).and_then(Value::as_f64).unwrap_or(default)
}

/// A `list` option as non-empty trimmed strings.
pub(crate) fn opt_lines(w: &Widget, key: &str) -> Vec<String> {
    w.options
        .get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect())
        .unwrap_or_default()
}

/// The widget must be one of `kinds` (an action is only valid for the widgets that declare it).
pub(crate) fn require_kind(w: &Widget, kinds: &[&str]) -> Result<()> {
    if !kinds.contains(&w.kind.as_str()) {
        bail!("this widget cannot do that");
    }
    Ok(())
}

/// Minimum gap between two writes per key (a button held down must not hammer a service).
#[derive(Default)]
pub(crate) struct Throttle(Mutex<HashMap<String, Instant>>);

impl Throttle {
    pub fn check(&self, key: &str, gap: Duration) -> Result<()> {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if m.get(key).is_some_and(|t| now.duration_since(*t) < gap) {
            bail!("too fast, try again in a moment");
        }
        m.insert(key.to_string(), now);
        Ok(())
    }
}

/// JPEG thumbnail (longest side at most `max` px) of an image answer; `None` when it is not an image.
pub(crate) fn jpeg_thumb(bytes: &[u8], max: u32) -> Option<Vec<u8>> {
    let img = crate::picture::opaque(image::load_from_memory(bytes).ok()?);
    let img = if img.width() > max || img.height() > max { img.thumbnail(max, max) } else { img };
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::Cursor::new(&mut out), 80);
    img.to_rgb8().write_with_encoder(enc).ok()?;
    Some(out)
}

pub(crate) fn base64(data: &[u8]) -> String {
    crate::providers::web_accounts::net::base64(data)
}

pub fn register(reg: &mut crate::platform::Registry) {
    media::register(reg);
    spotify::register(reg);
    plex::register(reg);
    soundboard::register(reg);
    radio::register(reg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throttle_blocks_a_second_call_inside_the_gap() {
        let t = Throttle::default();
        assert!(t.check("a", Duration::from_secs(5)).is_ok());
        assert!(t.check("a", Duration::from_secs(5)).is_err());
        assert!(t.check("b", Duration::from_secs(5)).is_ok());
    }

    #[test]
    fn kind_check() {
        let w = crate::providers::web_accounts::testutil::widget("media-seek", json!({}));
        assert!(require_kind(&w, &["media-seek"]).is_ok());
        assert!(require_kind(&w, &["media-modes"]).is_err());
    }
}
