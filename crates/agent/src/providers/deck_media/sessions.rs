//! Every Windows media session (SMTC) with seek, shuffle and repeat, and the "selected player"
//! the Control Deck media widgets operate. Non-Windows systems report `unsupported`.

use std::sync::Mutex;

use anyhow::{bail, Result};
use serde_json::{json, Value};

use crate::providers::media_input::smtc::Media;

/// One media session as the deck widgets see it.
#[derive(Debug, Clone, PartialEq)]
pub struct Detail {
    /// Source app user model id (unique per player app).
    pub id: String,
    pub media: Media,
    /// The session Windows itself considers current.
    pub is_current: bool,
    pub can_seek: bool,
    pub can_shuffle: bool,
    pub can_repeat: bool,
    pub shuffle: Option<bool>,
    /// `none`, `track` or `list`.
    pub repeat: Option<&'static str>,
}

impl Detail {
    pub fn to_json(&self) -> Value {
        let m = &self.media;
        json!({
            "id": self.id, "app": m.app, "title": m.title, "artist": m.artist, "album": m.album,
            "status": m.status, "pos_ms": m.pos_ms, "dur_ms": m.dur_ms,
            "can_prev": m.can_prev, "can_next": m.can_next, "can_toggle": m.can_toggle,
            "can_seek": self.can_seek, "can_shuffle": self.can_shuffle, "can_repeat": self.can_repeat,
            "shuffle": self.shuffle, "repeat": self.repeat, "current": self.is_current,
        })
    }
}

/// Player chosen in the Media sources widget (empty = follow Windows' current session).
static SELECTED: Mutex<String> = Mutex::new(String::new());

pub fn selected() -> String {
    SELECTED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn set_selected(id: &str) {
    *SELECTED.lock().unwrap_or_else(|e| e.into_inner()) = id.to_string();
}

fn same(a: &str, b: &str) -> bool {
    !a.is_empty() && a.eq_ignore_ascii_case(b)
}

/// Index of the session a widget operates: its pinned player (id or app name), else the selected
/// one, else the session Windows considers current, else the first.
pub fn resolve(list: &[Detail], pinned: &str, selected: &str) -> Option<usize> {
    let find = |name: &str| list.iter().position(|d| same(&d.id, name) || same(&d.media.app, name));
    let pinned = pinned.trim();
    if !pinned.is_empty() {
        return find(pinned);
    }
    find(selected)
        .or_else(|| list.iter().position(|d| d.is_current))
        .or(if list.is_empty() { None } else { Some(0) })
}

pub fn list() -> Result<Vec<Detail>> {
    // development hook: `RUSTBOX_DECK_SESSIONS=<json file>` replaces the system sessions (screenshots, demos)
    if let Ok(path) = std::env::var("RUSTBOX_DECK_SESSIONS") {
        let text = std::fs::read_to_string(path)?;
        return Ok(parse_fixture(&serde_json::from_str::<Value>(&text)?));
    }
    imp::list()
}

fn parse_fixture(v: &Value) -> Vec<Detail> {
    let leak = |s: &str| -> &'static str {
        match s {
            "playing" => "playing",
            "paused" => "paused",
            _ => "stopped",
        }
    };
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|s| Detail {
                    id: s["id"].as_str().unwrap_or("").into(),
                    media: Media {
                        app: s["app"].as_str().unwrap_or("").into(),
                        title: s["title"].as_str().unwrap_or("").into(),
                        artist: s["artist"].as_str().unwrap_or("").into(),
                        album: String::new(),
                        status: leak(s["status"].as_str().unwrap_or("")),
                        pos_ms: s["pos_ms"].as_i64(),
                        dur_ms: s["dur_ms"].as_i64(),
                        can_prev: s["can_prev"].as_bool().unwrap_or(false),
                        can_next: s["can_next"].as_bool().unwrap_or(false),
                        can_toggle: s["can_toggle"].as_bool().unwrap_or(false),
                    },
                    is_current: s["current"].as_bool().unwrap_or(false),
                    can_seek: s["can_seek"].as_bool().unwrap_or(false),
                    can_shuffle: s["can_shuffle"].as_bool().unwrap_or(false),
                    can_repeat: s["can_repeat"].as_bool().unwrap_or(false),
                    shuffle: s["shuffle"].as_bool(),
                    repeat: match s["repeat"].as_str() {
                        Some("track") => Some("track"),
                        Some("list") => Some("list"),
                        Some(_) => Some("none"),
                        None => None,
                    },
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn control(id: &str, op: &str) -> Result<()> {
    if !["play_pause", "play", "pause", "stop", "next", "prev"].contains(&op) {
        bail!("unknown media operation '{op}'");
    }
    imp::control(id, op)
}

pub fn seek(id: &str, pos_ms: i64) -> Result<()> {
    if pos_ms < 0 {
        bail!("the position must not be negative");
    }
    imp::seek(id, pos_ms)
}

pub fn set_shuffle(id: &str, on: bool) -> Result<()> {
    imp::set_shuffle(id, on)
}

pub fn set_repeat(id: &str, mode: &str) -> Result<()> {
    if !["none", "track", "list"].contains(&mode) {
        bail!("unknown repeat mode '{mode}'");
    }
    imp::set_repeat(id, mode)
}

#[cfg(windows)]
mod imp {
    use anyhow::{anyhow, Result};
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
    };
    use windows::Media::MediaPlaybackAutoRepeatMode as Repeat;

    use super::Detail;
    use crate::providers::media_input::smtc;

    /// The players Windows knows.
    fn sessions() -> Result<Vec<Session>> {
        let all = smtc::ask(Manager::GetSessions)?;
        Ok(all.map(|l| l.into_iter().collect()).unwrap_or_default())
    }

    fn id_of(s: &Session) -> String {
        s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default()
    }

    fn find(id: &str) -> Result<Session> {
        for s in sessions()? {
            if id_of(&s).eq_ignore_ascii_case(id) {
                return Ok(s);
            }
        }
        Err(anyhow!("that player is no longer running"))
    }

    pub fn list() -> Result<Vec<Detail>> {
        let current = smtc::ask(Manager::GetCurrentSession)?.map(|s| id_of(&s));
        let mut out = Vec::new();
        for s in sessions()? {
            let Ok(media) = smtc::describe(&s) else { continue };
            let id = id_of(&s);
            let (mut can_seek, mut can_shuffle, mut can_repeat) = (false, false, false);
            let (mut shuffle, mut repeat) = (None, None);
            if let Ok(info) = s.GetPlaybackInfo() {
                if let Ok(c) = info.Controls() {
                    can_seek = c.IsPlaybackPositionEnabled().unwrap_or(false);
                    can_shuffle = c.IsShuffleEnabled().unwrap_or(false);
                    can_repeat = c.IsRepeatEnabled().unwrap_or(false);
                }
                shuffle = info.IsShuffleActive().ok().and_then(|r| r.Value().ok());
                repeat = info.AutoRepeatMode().ok().and_then(|r| r.Value().ok()).map(|m| match m {
                    Repeat::Track => "track",
                    Repeat::List => "list",
                    _ => "none",
                });
            }
            out.push(Detail {
                is_current: current.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(&id)),
                id,
                media,
                can_seek,
                can_shuffle,
                can_repeat,
                shuffle,
                repeat,
            });
        }
        Ok(out)
    }

    fn ensure(ok: bool) -> Result<()> {
        if ok {
            Ok(())
        } else {
            Err(anyhow!("the player refused the command"))
        }
    }

    pub fn control(id: &str, op: &str) -> Result<()> {
        let s = find(id)?;
        ensure(match op {
            "play_pause" => s.TryTogglePlayPauseAsync()?.join()?,
            "play" => s.TryPlayAsync()?.join()?,
            "pause" => s.TryPauseAsync()?.join()?,
            "stop" => s.TryStopAsync()?.join()?,
            "next" => s.TrySkipNextAsync()?.join()?,
            _ => s.TrySkipPreviousAsync()?.join()?,
        })
    }

    pub fn seek(id: &str, pos_ms: i64) -> Result<()> {
        let s = find(id)?;
        // 100 ns ticks, relative to the timeline start
        let start = s.GetTimelineProperties().ok().and_then(|t| t.StartTime().ok()).map_or(0, |d| d.Duration);
        ensure(s.TryChangePlaybackPositionAsync(start + pos_ms * 10_000)?.join()?)
    }

    pub fn set_shuffle(id: &str, on: bool) -> Result<()> {
        ensure(find(id)?.TryChangeShuffleActiveAsync(on)?.join()?)
    }

    pub fn set_repeat(id: &str, mode: &str) -> Result<()> {
        let m = match mode {
            "track" => Repeat::Track,
            "list" => Repeat::List,
            _ => Repeat::None,
        };
        ensure(find(id)?.TryChangeAutoRepeatModeAsync(m)?.join()?)
    }
}

#[cfg(not(windows))]
mod imp {
    use anyhow::{bail, Result};

    use super::Detail;

    const NO: &str = "media sessions are only supported on Windows";
    pub fn list() -> Result<Vec<Detail>> {
        bail!(NO)
    }
    pub fn control(_: &str, _: &str) -> Result<()> {
        bail!(NO)
    }
    pub fn seek(_: &str, _: i64) -> Result<()> {
        bail!(NO)
    }
    pub fn set_shuffle(_: &str, _: bool) -> Result<()> {
        bail!(NO)
    }
    pub fn set_repeat(_: &str, _: &str) -> Result<()> {
        bail!(NO)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn det(id: &str, app: &str, current: bool) -> Detail {
        Detail {
            id: id.into(),
            media: Media { app: app.into(), title: "T".into(), status: "playing", ..Media::default() },
            is_current: current,
            can_seek: true,
            can_shuffle: true,
            can_repeat: true,
            shuffle: Some(false),
            repeat: Some("none"),
        }
    }

    #[test]
    fn resolves_pinned_selected_current() {
        let l = vec![det("Spotify.exe", "Spotify", false), det("chrome.exe", "Chrome", true)];
        assert_eq!(resolve(&l, "", ""), Some(1), "windows current by default");
        assert_eq!(resolve(&l, "", "spotify.exe"), Some(0), "selection wins");
        assert_eq!(resolve(&l, "chrome", "spotify.exe"), Some(1), "pinned wins over the selection");
        assert_eq!(resolve(&l, "VLC", ""), None, "a pinned player that is not running is not replaced");
        assert_eq!(resolve(&l, "", "gone.exe"), Some(1), "stale selection falls back");
        assert_eq!(resolve(&[], "", ""), None);
    }

    #[test]
    fn rejects_bad_arguments_before_touching_the_system() {
        assert!(control("x", "explode").is_err());
        assert!(seek("x", -5).is_err());
        assert!(set_repeat("x", "forever").is_err());
    }

    #[test]
    fn fixture_parses() {
        let l = parse_fixture(&json!([{ "id": "a", "app": "A", "status": "playing", "dur_ms": 5, "can_seek": true, "repeat": "list", "current": true }]));
        assert_eq!(l.len(), 1);
        assert!(l[0].can_seek && l[0].is_current);
        assert_eq!(l[0].repeat, Some("list"));
        assert_eq!(l[0].media.status, "playing");
        assert!(parse_fixture(&json!("junk")).is_empty());
    }

    #[test]
    fn detail_json() {
        let v = det("a", "A", true).to_json();
        assert_eq!(v["repeat"], "none");
        assert_eq!(v["can_seek"], true);
    }
}
