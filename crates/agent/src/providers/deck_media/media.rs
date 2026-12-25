//! Media sources, remote, seek, shuffle/repeat and sleep timer: the feed `dmedia` (every session) and
//! the actions that operate the player a widget resolves (its pinned player, else the selection).

use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use super::sessions::{self, Detail};
use super::sleep;
use super::{opt_f64, opt_str, require_kind, unsupported, SUPPORTED};
use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};

struct Feed;
impl Provider for Feed {
    fn name(&self) -> &'static str {
        "dmedia"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        if !SUPPORTED {
            return Ok(unsupported());
        }
        let list = sessions::list()?;
        let sel = sessions::selected();
        let selected = sessions::resolve(&list, "", &sel).map(|i| list[i].id.clone());
        Ok(json!({
            "supported": true,
            "selected": selected,
            "sessions": list.iter().map(Detail::to_json).collect::<Vec<_>>(),
        }))
    }
}

struct SleepFeed;
impl Provider for SleepFeed {
    fn name(&self) -> &'static str {
        "dmedia-sleep"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        if !SUPPORTED {
            return Ok(unsupported());
        }
        let mut v = sleep::global().status(sleep::now_s());
        v["supported"] = json!(true);
        Ok(v)
    }
}

/// The session a widget operates, from the current list.
pub fn target(list: &[Detail], w: &Widget) -> Result<Detail> {
    // "Now playing" shows the player Windows calls current, whatever the deck selected
    if let Some(d) = list.iter().find(|d| d.is_current && w.kind == "media") {
        return Ok(d.clone());
    }
    sessions::resolve(list, opt_str(w, "player"), &sessions::selected())
        .map(|i| list[i].clone())
        .ok_or_else(|| anyhow!("no media player is running"))
}

/// Next repeat mode in the cycle none -> list -> track -> none.
pub fn next_repeat(cur: Option<&str>) -> &'static str {
    match cur {
        Some("list") => "track",
        Some("track") => "none",
        _ => "list",
    }
}

struct Actions;
impl ActionHandler for Actions {
    fn actions(&self) -> &'static [&'static str] {
        &["dmedia.select", "dmedia.control", "dmedia.seek", "dmedia.mode", "dmedia.sleep"]
    }

    fn handle(&self, _: &ProviderCtx, w: &Widget, action: &str, args: &Value) -> Result<Value> {
        if !SUPPORTED {
            bail!("media sessions are only supported on Windows");
        }
        let list = sessions::list()?;
        match action {
            "dmedia.select" => {
                require_kind(w, &["media-sources", "media-remote"])?;
                let id = args["id"].as_str().unwrap_or("");
                let Some(d) = list.iter().find(|d| d.id == id) else {
                    bail!("that player is no longer running");
                };
                sessions::set_selected(&d.id);
                Ok(json!(d.id))
            }
            "dmedia.control" => {
                require_kind(w, &["media-remote"])?;
                let d = target(&list, w)?;
                let op = args["op"].as_str().unwrap_or("");
                sessions::control(&d.id, op)?;
                Ok(Value::Null)
            }
            "dmedia.seek" => {
                require_kind(w, &["media-seek", "media"])?;
                let d = target(&list, w)?;
                if !d.can_seek {
                    bail!("{} does not allow seeking", d.media.app);
                }
                let dur = d.media.dur_ms.ok_or_else(|| anyhow!("the length of this track is unknown"))?;
                let pos = if let Some(p) = args["pos_ms"].as_i64() {
                    p
                } else if let Some(delta) = args["delta_ms"].as_i64() {
                    d.media.pos_ms.unwrap_or(0) + delta.clamp(-600_000, 600_000)
                } else {
                    bail!("pos_ms or delta_ms is required");
                };
                sessions::seek(&d.id, pos.clamp(0, dur))?;
                Ok(Value::Null)
            }
            "dmedia.mode" => {
                require_kind(w, &["media-modes"])?;
                let d = target(&list, w)?;
                match args["mode"].as_str().unwrap_or("") {
                    "shuffle" => {
                        if !d.can_shuffle {
                            bail!("{} does not support shuffle", d.media.app);
                        }
                        let on = args["value"].as_bool().unwrap_or(!d.shuffle.unwrap_or(false));
                        sessions::set_shuffle(&d.id, on)?;
                    }
                    "repeat" => {
                        if !d.can_repeat {
                            bail!("{} does not support repeat", d.media.app);
                        }
                        let mode = args["value"].as_str().unwrap_or_else(|| next_repeat(d.repeat));
                        sessions::set_repeat(&d.id, mode)?;
                    }
                    _ => bail!("mode must be shuffle or repeat"),
                }
                Ok(Value::Null)
            }
            "dmedia.sleep" => {
                require_kind(w, &["media-sleep"])?;
                let s = sleep::global();
                match args["op"].as_str().unwrap_or("") {
                    "cancel" => s.cancel(&sleep::Real),
                    "start" => {
                        let d = target(&list, w)?;
                        let minutes = args["minutes"].as_f64().unwrap_or_else(|| opt_f64(w, "minutes", 30.0));
                        if !(1.0..=sleep::MAX_MINUTES).contains(&minutes) {
                            bail!("minutes must be between 1 and {}", sleep::MAX_MINUTES);
                        }
                        s.start(sleep::now_s(), minutes, &d.id, &d.media.app, &sleep::Real);
                        sleep::ensure_runner();
                    }
                    _ => bail!("op must be start or cancel"),
                }
                Ok(Value::Null)
            }
            other => bail!("unknown action {other}"),
        }
    }
}

pub fn register(reg: &mut Registry) {
    reg.register_provider(Box::new(Feed));
    reg.register_provider(Box::new(SleepFeed));
    reg.register_action_handler(Box::new(Actions));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::deck_media::sessions::tests::det;

    #[test]
    fn repeat_cycle() {
        assert_eq!(next_repeat(Some("none")), "list");
        assert_eq!(next_repeat(None), "list");
        assert_eq!(next_repeat(Some("list")), "track");
        assert_eq!(next_repeat(Some("track")), "none");
    }

    #[test]
    fn target_uses_pinned_player_and_errors_when_missing() {
        let l = vec![det("Spotify.exe", "Spotify", true), det("vlc.exe", "Vlc", false)];
        let w = crate::providers::web_accounts::testutil::widget("media-seek", json!({ "player": "vlc" }));
        assert_eq!(target(&l, &w).unwrap().id, "vlc.exe");
        let w = crate::providers::web_accounts::testutil::widget("media-seek", json!({ "player": "mpv" }));
        assert!(target(&l, &w).is_err());
        let w = crate::providers::web_accounts::testutil::widget("media-seek", json!({}));
        assert_eq!(target(&l, &w).unwrap().id, "Spotify.exe");
        // "Now playing" goes with what it shows
        sessions::set_selected("vlc.exe");
        assert_eq!(target(&l, &w).unwrap().id, "vlc.exe");
        let w = crate::providers::web_accounts::testutil::widget("media", json!({}));
        assert_eq!(target(&l, &w).unwrap().id, "Spotify.exe");
        sessions::set_selected("");
    }
}
