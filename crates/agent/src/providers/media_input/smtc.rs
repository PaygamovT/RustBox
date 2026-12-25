//! Now playing and transport controls through the Windows system media transport controls
//! (SMTC): the same session list the volume flyout and media keys use.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::Result;

/// What the current media session says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Media {
    /// Friendly app name (`Spotify`), derived from the app user model id.
    pub app: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// `playing`, `paused` or `stopped`.
    pub status: &'static str,
    pub pos_ms: Option<i64>,
    pub dur_ms: Option<i64>,
    pub can_prev: bool,
    pub can_next: bool,
    pub can_toggle: bool,
}

impl Media {
    /// Identity of the track (cover art and lyrics are cached by it).
    pub fn key(&self) -> String {
        format!("{}\u{1}{}\u{1}{}\u{1}{}", self.app, self.title, self.artist, self.album)
    }
}

/// Short, readable name from an AppUserModelId (`Spotify.exe`, `SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify`).
pub fn friendly_app(id: &str) -> String {
    // browsers add their profile or a web app ("Chrome.UserData.Profile2"), Firefox is a number
    const KNOWN: [(&str, &str); 10] = [
        ("chrome", "Chrome"),
        ("msedge", "Edge"),
        ("firefox", "Firefox"),
        ("308046b0af4a39cb", "Firefox"),
        ("opera", "Opera"),
        ("brave", "Brave"),
        ("vivaldi", "Vivaldi"),
        ("yandex", "Yandex"),
        ("telegram", "Telegram"),
        ("zunemusic", "Media Player"),
    ];
    let low = id.to_lowercase();
    if let Some((_, name)) = KNOWN.iter().find(|(part, _)| low.contains(part)) {
        return name.to_string();
    }
    let base = id.rsplit(['!', '\\', '/']).next().unwrap_or(id);
    let base = base.strip_suffix(".exe").or_else(|| base.strip_suffix(".EXE")).unwrap_or(base);
    let base = base.split('_').next().unwrap_or(base);
    let base = base.rsplit('.').next().unwrap_or(base);
    let mut c = base.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

struct Cache {
    at: Instant,
    media: Option<Media>,
    art_key: String,
    art: Option<Vec<u8>>,
    art_tried: Instant,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

/// Current session (cached for 400 ms so several feeds share one query).
pub fn current() -> Result<Option<Media>> {
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(c) = g.as_ref() {
        if c.at.elapsed() < Duration::from_millis(400) {
            return Ok(c.media.clone());
        }
    }
    let media = imp::query()?;
    let (art_key, art, art_tried) = match g.take() {
        Some(c) => (c.art_key, c.art, c.art_tried),
        None => (String::new(), None, Instant::now() - Duration::from_secs(60)),
    };
    *g = Some(Cache {
        at: Instant::now(),
        media: media.clone(),
        art_key,
        art,
        art_tried,
    });
    Ok(media)
}

/// Cover art of the current track as JPEG bytes (fetched once per track, retried every 5 s while missing).
pub fn art_for(m: &Media) -> Option<Vec<u8>> {
    let key = m.key();
    {
        let g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = g.as_ref() {
            if c.art_key == key && (c.art.is_some() || c.art_tried.elapsed() < Duration::from_secs(5)) {
                return c.art.clone();
            }
        }
    }
    let art = imp::thumbnail().ok().flatten().and_then(|b| shrink(&b));
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(c) = g.as_mut() {
        c.art_key = key;
        c.art = art.clone();
        c.art_tried = Instant::now();
    }
    art
}

fn shrink(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = crate::picture::opaque(image::load_from_memory(bytes).ok()?);
    let img = if img.width() > 400 || img.height() > 400 { img.thumbnail(400, 400) } else { img };
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::Cursor::new(&mut out), 78);
    img.to_rgb8().write_with_encoder(enc).ok()?;
    Some(out)
}

pub fn control(op: &str) -> Result<()> {
    imp::control(op)
}

#[cfg(windows)]
mod imp {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use anyhow::{anyhow, bail, Result};
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };
    use windows::Storage::Streams::DataReader;

    use super::{friendly_app, Media};
    use crate::providers::media_input::com;

    /// The one manager of this process. Windows keeps informing every manager that was ever
    /// requested, so a new one for each question makes every change of the track more expensive
    /// the longer the agent runs.
    static MANAGER: Mutex<Option<(Instant, Manager)>> = Mutex::new(None);

    /// In case Windows' media service was restarted without an error showing up here.
    const RENEW: Duration = Duration::from_secs(3600);

    /// Ask the session manager. A null answer is `Ok(None)`; an error makes the next call start over.
    pub fn ask<T>(question: impl FnOnce(&Manager) -> windows::core::Result<T>) -> Result<Option<T>> {
        com::init();
        let mut kept = MANAGER.lock().unwrap_or_else(|e| e.into_inner());
        if kept.as_ref().is_none_or(|(t, _)| t.elapsed() > RENEW) {
            *kept = Some((Instant::now(), Manager::RequestAsync()?.join()?));
        }
        let manager = kept.as_ref().map(|(_, m)| m.clone()).ok_or_else(|| anyhow!("no media service"))?;
        drop(kept);
        match question(&manager) {
            Ok(v) => Ok(Some(v)),
            Err(e) if e.code().is_ok() => Ok(None),
            Err(e) => {
                *MANAGER.lock().unwrap_or_else(|e| e.into_inner()) = None;
                Err(e.into())
            }
        }
    }

    fn session() -> Result<Option<Session>> {
        ask(Manager::GetCurrentSession)
    }

    pub fn query() -> Result<Option<Media>> {
        let Some(s) = session()? else { return Ok(None) };
        describe(&s).map(Some)
    }

    /// What one session says (also used by the Control Deck widgets for sessions other than the current one).
    pub fn describe(s: &Session) -> Result<Media> {
        let props = s.TryGetMediaPropertiesAsync()?.join()?;
        let info = s.GetPlaybackInfo()?;
        let status = match info.PlaybackStatus()? {
            Status::Playing => "playing",
            Status::Paused => "paused",
            _ => "stopped",
        };
        let (mut pos_ms, mut dur_ms) = (None, None);
        if let Ok(t) = s.GetTimelineProperties() {
            let end = t.EndTime().map(|d| d.Duration / 10_000).unwrap_or(0);
            let start = t.StartTime().map(|d| d.Duration / 10_000).unwrap_or(0);
            let mut pos = t.Position().map(|d| d.Duration / 10_000).unwrap_or(0) - start;
            if end > start {
                dur_ms = Some(end - start);
            }
            if status == "playing" {
                if let Ok(updated) = t.LastUpdatedTime() {
                    // DateTime = 100 ns ticks since 1601-01-01
                    let now_ticks = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos() as i64 / 100 + 116_444_736_000_000_000)
                        .unwrap_or(0);
                    let behind = (now_ticks - updated.UniversalTime) / 10_000;
                    if (0..6 * 3_600_000).contains(&behind) {
                        pos += behind;
                    }
                }
            }
            if pos >= 0 {
                pos_ms = Some(dur_ms.map_or(pos, |d| pos.min(d)));
            }
        }
        let ctl = info.Controls().ok();
        let flag = |f: fn(&windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackControls) -> windows::core::Result<bool>| {
            ctl.as_ref().and_then(|c| f(c).ok()).unwrap_or(false)
        };
        Ok(Media {
            app: friendly_app(&s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default()),
            title: props.Title()?.to_string(),
            artist: props.Artist()?.to_string(),
            album: props.AlbumTitle()?.to_string(),
            status,
            pos_ms,
            dur_ms,
            can_prev: flag(|c| c.IsPreviousEnabled()),
            can_next: flag(|c| c.IsNextEnabled()),
            can_toggle: flag(|c| c.IsPlayPauseToggleEnabled()) || flag(|c| c.IsPlayEnabled()),
        })
    }

    pub fn thumbnail() -> Result<Option<Vec<u8>>> {
        let Some(s) = session()? else { return Ok(None) };
        let props = s.TryGetMediaPropertiesAsync()?.join()?;
        let Ok(thumb) = props.Thumbnail() else { return Ok(None) };
        let stream = thumb.OpenReadAsync()?.join()?;
        let size = stream.Size()?;
        if size == 0 || size > 8 * 1024 * 1024 {
            return Ok(None);
        }
        let reader = DataReader::CreateDataReader(&stream)?;
        reader.LoadAsync(size as u32)?.join()?;
        let mut buf = vec![0u8; size as usize];
        reader.ReadBytes(&mut buf)?;
        Ok(Some(buf))
    }

    pub fn control(op: &str) -> Result<()> {
        let s = session()?.ok_or_else(|| anyhow!("nothing is playing"))?;
        let ok = match op {
            "play_pause" => s.TryTogglePlayPauseAsync()?.join()?,
            "play" => s.TryPlayAsync()?.join()?,
            "pause" => s.TryPauseAsync()?.join()?,
            "stop" => s.TryStopAsync()?.join()?,
            "next" => s.TrySkipNextAsync()?.join()?,
            "prev" => s.TrySkipPreviousAsync()?.join()?,
            other => bail!("unknown media operation '{other}'"),
        };
        if !ok {
            bail!("the player refused the command");
        }
        Ok(())
    }
}

#[cfg(windows)]
pub(crate) use imp::{ask, describe};

#[cfg(not(windows))]
mod imp {
    use super::Media;
    use anyhow::{bail, Result};

    pub fn query() -> Result<Option<Media>> {
        let Some(n) = crate::hostos::media::query()? else {
            return Ok(None);
        };
        Ok(Some(Media {
            app: n.app,
            title: n.title,
            artist: n.artist,
            album: n.album,
            status: n.status,
            pos_ms: n.pos_ms,
            dur_ms: n.dur_ms,
            // MPRIS / AppleScript offer no capability flags: let the buttons try
            can_prev: true,
            can_next: true,
            can_toggle: true,
        }))
    }
    pub fn thumbnail() -> Result<Option<Vec<u8>>> {
        Ok(None)
    }
    pub fn control(op: &str) -> Result<()> {
        if !cfg!(unix) {
            bail!("media session is only supported on Windows, Linux and macOS");
        }
        crate::hostos::media::control(op)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_names() {
        assert_eq!(friendly_app("Spotify.exe"), "Spotify");
        assert_eq!(friendly_app("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), "Spotify");
        assert_eq!(friendly_app("chrome.exe"), "Chrome");
        assert_eq!(friendly_app("Chrome.UserData.Profile2"), "Chrome");
        assert_eq!(friendly_app("Chrome._crx_cinhimbnkkaeohfgghhklpk"), "Chrome");
        assert_eq!(friendly_app("MSEdge.UserData.Default"), "Edge");
        assert_eq!(friendly_app("308046B0AF4A39CB"), "Firefox");
        assert_eq!(friendly_app("AIMP.exe"), "AIMP");
        assert_eq!(friendly_app(""), "");
    }
}
