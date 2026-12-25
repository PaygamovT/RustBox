//! Group "media-input" (Computer category): now playing, volume, spectrum, lyrics, shortcuts,
//! button, trackpad, clipboard history, command and app console.
//!
//! Feeds (all demand driven, Windows only; other systems answer `{"supported": false}`):
//!
//! | feed | interval | data |
//! |---|---|---|
//! | `media` | 1 s | `{supported, active, app, title, artist, album, status, pos_ms, dur_ms, can_prev, can_next, can_toggle, key}` |
//! | `media-art` | 2 s | `{key, jpeg}` cover as base64 JPEG (changes only with the track) |
//! | `volume` | 1 s | `{supported, level 0..100, muted}` |
//! | `spectrum:<bars>` | 1 s | `{supported, bars, fps, frames: [[0..255 x bars] ...]}`: the frames since the last sample (the platform minimum interval is 1 s, the phone plays them back at `fps`) |
//! | `lyrics:<lookup>` | 2 s | `{supported, lookup, key, found, instrumental, synced: [[ms, text]], plain: [text]}`; the web is asked only when `lookup` is `true` |
//! | `clipboard:<record>` | 1 s | `{supported, recording, items: [text]}` (history is in memory, cleared when recording is off) |
//! | `command:<secs>:<command>` | `secs` | `{output, code, error}` of the configured command |
//! | `fgapp` | 1 s | `{supported, exe}` of the window in front |
//!
//! Actions (declared by the widgets; every handler re-reads the widget's options from the current
//! config, so a request can only trigger what the config says): `media.control {op}`,
//! `volume.set {level}`, `volume.mute {muted?}`, `volume.step {delta}`, `shortcut.run {index?}`,
//! `input.mouse {op, ...}` (needs option `control: true`), `clipboard.copy {index}`,
//! `console.key {slot | dial}` (needs option `control: true`).
//!
//! Safety: key and mouse injection is rate limited (`keys::KEY_LIMIT`, `keys::MOUSE_LIMIT`),
//! commands have timeouts and size-limited output, clipboard text is never logged.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};

#[path = "media_input/audio.rs"]
pub(crate) mod audio;
#[path = "media_input/clip.rs"]
mod clip;
#[path = "media_input/com.rs"]
pub(crate) mod com;
#[path = "media_input/exec.rs"]
pub(crate) mod exec;
#[path = "media_input/fft.rs"]
mod fft;
#[path = "media_input/fg.rs"]
mod fg;
#[path = "media_input/keys.rs"]
pub(crate) mod keys;
#[path = "media_input/lyrics.rs"]
mod lyrics;
#[path = "media_input/profile.rs"]
mod profile;
#[path = "media_input/smtc.rs"]
pub(crate) mod smtc;

const SUPPORTED: bool = cfg!(windows);
/// Media session and master volume also work on Linux (playerctl, wpctl/pactl) and macOS (osascript).
const MEDIA_SUPPORTED: bool = cfg!(any(windows, unix));

fn unsupported() -> Value {
    json!({ "supported": false })
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

/// A list option (`list` kind) as strings.
fn opt_lines(w: &Widget, key: &str) -> Vec<String> {
    w.options
        .get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn opt_bool(w: &Widget, key: &str) -> bool {
    w.options.get(key).and_then(Value::as_bool).unwrap_or(false)
}

// ---------------------------------------------------------------- feeds

struct MediaFeed;
impl Provider for MediaFeed {
    fn name(&self) -> &'static str {
        "media"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        if !MEDIA_SUPPORTED {
            return Ok(unsupported());
        }
        Ok(match smtc::current()? {
            None => json!({ "supported": true, "active": false }),
            Some(m) => json!({
                "supported": true, "active": true, "app": m.app, "title": m.title, "artist": m.artist,
                "album": m.album, "status": m.status, "pos_ms": m.pos_ms, "dur_ms": m.dur_ms,
                "can_prev": m.can_prev, "can_next": m.can_next, "can_toggle": m.can_toggle,
                "key": m.key(),
            }),
        })
    }
}

struct ArtFeed;
impl Provider for ArtFeed {
    fn name(&self) -> &'static str {
        "media-art"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(2)
    }
    fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        if !MEDIA_SUPPORTED {
            return Ok(unsupported());
        }
        let Some(m) = smtc::current()? else {
            return Ok(json!({ "key": "", "jpeg": null }));
        };
        let art = smtc::art_for(&m);
        Ok(json!({ "key": m.key(), "jpeg": art.map(|a| base64(&a)) }))
    }
}

struct VolumeFeed;
impl Provider for VolumeFeed {
    fn name(&self) -> &'static str {
        "volume"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        if !MEDIA_SUPPORTED {
            return Ok(unsupported());
        }
        let v = audio::volume()?;
        Ok(json!({ "supported": true, "level": v.level, "muted": v.muted }))
    }
}

struct SpectrumFeed;
impl Provider for SpectrumFeed {
    fn name(&self) -> &'static str {
        "spectrum"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, _: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        if !SUPPORTED {
            return Ok(unsupported());
        }
        let bars = param.and_then(|p| p.parse::<usize>().ok()).unwrap_or(24).clamp(4, 48);
        let frames = audio::spectrum_frames(bars)?;
        Ok(json!({ "supported": true, "bars": bars, "fps": audio::FPS, "frames": frames }))
    }
}

/// Lyrics of the track in `media`, fetched at most once per track (and retried every 60 s on failure).
struct LyricsFeed {
    cache: Mutex<Option<(String, Value, Instant, bool)>>,
}
impl Provider for LyricsFeed {
    fn name(&self) -> &'static str {
        "lyrics"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(2)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        if !MEDIA_SUPPORTED {
            return Ok(unsupported());
        }
        let lookup = param == Some("true");
        let Some(m) = smtc::current()? else {
            return Ok(json!({ "supported": true, "lookup": lookup, "key": "", "found": false }));
        };
        let key = m.key();
        let mut base = json!({ "supported": true, "lookup": lookup, "key": key, "found": false });
        if !lookup {
            return Ok(base);
        }
        let hit = {
            let c = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            c.as_ref()
                .filter(|(k, _, at, failed)| *k == key && (!*failed || at.elapsed() < Duration::from_secs(60)))
                .map(|(_, v, _, _)| v.clone())
        };
        let found = match hit {
            Some(v) => v,
            None => {
                let r = lyrics::lookup(&ctx.http, &m.title, &m.artist, &m.album, m.dur_ms.map(|d| d / 1000));
                let (v, failed) = match r {
                    Ok(Some(v)) => (v, false),
                    Ok(None) => (json!({ "found": false }), false),
                    Err(_) => (json!({ "found": false, "error": "lookup failed" }), true),
                };
                *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, v.clone(), Instant::now(), failed));
                v
            }
        };
        if let (Some(b), Some(f)) = (base.as_object_mut(), found.as_object()) {
            for (k, v) in f {
                b.insert(k.clone(), v.clone());
            }
        }
        Ok(base)
    }
}

struct ClipboardFeed;
impl Provider for ClipboardFeed {
    fn name(&self) -> &'static str {
        "clipboard"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, _: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        if !SUPPORTED {
            return Ok(unsupported());
        }
        if param != Some("true") {
            clip::clear();
            return Ok(json!({ "supported": true, "recording": false, "items": [] }));
        }
        let items = clip::poll()?;
        Ok(json!({ "supported": true, "recording": true, "items": items }))
    }
}

/// `<secs>:<command>` of the feed id.
fn parse_command_param(p: &str) -> Option<(u64, &str)> {
    let (secs, cmd) = p.split_once(':')?;
    let secs: u64 = secs.parse().ok()?;
    (!cmd.trim().is_empty()).then_some((secs.clamp(5, 86_400), cmd))
}

struct CommandFeed;
impl Provider for CommandFeed {
    fn name(&self) -> &'static str {
        "command"
    }
    fn interval(&self, param: Option<&str>) -> Duration {
        Duration::from_secs(param.and_then(parse_command_param).map_or(30, |p| p.0))
    }
    fn sample(&self, _: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let (_, cmd) = param
            .and_then(parse_command_param)
            .ok_or_else(|| anyhow!("no command configured"))?;
        Ok(match exec::run_shell_text(cmd, Duration::from_secs(8)) {
            Ok(out) => json!({ "output": out }),
            Err(e) => json!({ "output": "", "error": e.to_string() }),
        })
    }
}

struct FgFeed;
impl Provider for FgFeed {
    fn name(&self) -> &'static str {
        "fgapp"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        if !SUPPORTED {
            return Ok(unsupported());
        }
        Ok(json!({ "supported": true, "exe": fg::foreground_exe().unwrap_or_default() }))
    }
}

// ---------------------------------------------------------------- actions

/// Increments on every mouse button press so the auto-release timer only releases its own press.
static HELD_GEN: AtomicU64 = AtomicU64::new(0);
static HELD: Mutex<Option<keys::Button>> = Mutex::new(None);

fn arg_i32(args: &Value, key: &str, limit: i32) -> i32 {
    args.get(key)
        .and_then(Value::as_f64)
        .map_or(0, |v| (v.round() as i64).clamp(-i64::from(limit), i64::from(limit)) as i32)
}

fn mouse(w: &Widget, args: &Value) -> Result<Value> {
    if w.kind != "trackpad" || !opt_bool(w, "control") {
        bail!("mouse control is switched off for this widget");
    }
    if !keys::MOUSE_LIMIT.allow() {
        bail!("too many mouse events, slow down");
    }
    let op = args.get("op").and_then(Value::as_str).unwrap_or("");
    let button = args
        .get("button")
        .and_then(Value::as_str)
        .and_then(keys::Button::parse)
        .unwrap_or(keys::Button::Left);
    match op {
        "move" => keys::move_rel(arg_i32(args, "dx", 4000), arg_i32(args, "dy", 4000))?,
        "scroll" => keys::wheel(arg_i32(args, "dy", 1200), arg_i32(args, "dx", 1200))?,
        "click" => {
            let n = args.get("count").and_then(Value::as_u64).unwrap_or(1).clamp(1, 2);
            for _ in 0..n {
                keys::button(button, true)?;
                keys::button(button, false)?;
            }
        }
        "down" => {
            release_held();
            keys::button(button, true)?;
            *HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(button);
            let gen = HELD_GEN.fetch_add(1, Ordering::SeqCst) + 1;
            // a lost "up" (phone gone) must never leave a button stuck
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(20));
                if HELD_GEN.load(Ordering::SeqCst) == gen {
                    release_held();
                }
            });
        }
        "up" => release_held(),
        other => bail!("unknown mouse operation '{other}'"),
    }
    Ok(Value::Null)
}

fn release_held() {
    if let Some(b) = HELD.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = keys::button(b, false);
    }
}

struct Actions;
impl ActionHandler for Actions {
    fn actions(&self) -> &'static [&'static str] {
        &[
            "media.control",
            "volume.set",
            "volume.mute",
            "volume.step",
            "shortcut.run",
            "input.mouse",
            "numpad.key",
            "clipboard.copy",
            "console.key",
        ]
    }

    fn handle(&self, _ctx: &ProviderCtx, w: &Widget, action: &str, args: &Value) -> Result<Value> {
        let media_only = action.starts_with("media.") || action.starts_with("volume.");
        if !(SUPPORTED || MEDIA_SUPPORTED && media_only) {
            bail!("not supported on this operating system");
        }
        com::init();
        match action {
            "media.control" => {
                let op = args.get("op").and_then(Value::as_str).unwrap_or("play_pause");
                smtc::control(op)?;
                Ok(Value::Null)
            }
            "volume.set" => {
                let level = args.get("level").and_then(Value::as_f64).ok_or_else(|| anyhow!("level missing"))?;
                audio::set_level(level.round().clamp(0.0, 100.0) as u8)?;
                if level > 0.0 {
                    let _ = audio::set_mute(false);
                }
                Ok(Value::Null)
            }
            "volume.mute" => {
                let want = match args.get("muted").and_then(Value::as_bool) {
                    Some(m) => m,
                    None => !audio::volume()?.muted,
                };
                audio::set_mute(want)?;
                Ok(Value::Null)
            }
            "volume.step" => {
                let d = args.get("delta").and_then(Value::as_i64).unwrap_or(0).clamp(-100, 100);
                let v = audio::volume()?;
                audio::set_level((i64::from(v.level) + d).clamp(0, 100) as u8)?;
                if d > 0 {
                    let _ = audio::set_mute(false);
                }
                Ok(Value::Null)
            }
            "shortcut.run" => {
                let spec_text = match w.kind.as_str() {
                    "shortcuts" => {
                        let items = exec::parse_items(&opt_lines(w, "items"));
                        let i = args.get("index").and_then(Value::as_u64).ok_or_else(|| anyhow!("index missing"))? as usize;
                        items.get(i).ok_or_else(|| anyhow!("no such shortcut"))?.spec.clone()
                    }
                    "button" => w.options.get("action").and_then(Value::as_str).unwrap_or("").to_string(),
                    _ => bail!("not a shortcut widget"),
                };
                exec::execute(&exec::parse_spec(&spec_text)?)?;
                Ok(Value::Null)
            }
            "input.mouse" => mouse(w, args),
            "numpad.key" => {
                if w.kind != "numpad" || !opt_bool(w, "control") {
                    bail!("keypad control is switched off for this widget");
                }
                let key = args.get("key").and_then(Value::as_str).unwrap_or("");
                if keys::numpad_code(key).is_none() {
                    bail!("unknown keypad key");
                }
                if !keys::KEY_LIMIT.allow() {
                    bail!("too many key presses, slow down");
                }
                keys::press_numpad(key)?;
                Ok(Value::Null)
            }
            "clipboard.copy" => {
                if w.kind != "clipboard" || !opt_bool(w, "record") {
                    bail!("clipboard history is switched off for this widget");
                }
                let i = args.get("index").and_then(Value::as_u64).ok_or_else(|| anyhow!("index missing"))? as usize;
                let text = clip::item(i).ok_or_else(|| anyhow!("that entry is gone"))?;
                clip::set_text(&text)?;
                if opt_bool(w, "paste") && keys::KEY_LIMIT.allow() {
                    std::thread::sleep(Duration::from_millis(120));
                    keys::press(&keys::Combo::parse("ctrl+v")?)?;
                }
                Ok(Value::Null)
            }
            "console.key" => {
                if w.kind != "app-console" || !opt_bool(w, "control") {
                    bail!("key sending is switched off for this widget");
                }
                let profiles = profile::parse_profiles(&opt_lines(w, "profiles"));
                let exe = fg::foreground_exe().unwrap_or_default();
                let p = profile::pick(&profiles, &exe).ok_or_else(|| anyhow!("no profile for the app in front"))?;
                let slot = args.get("slot").and_then(Value::as_u64).map(|s| s as usize);
                let dial = args.get("dial").and_then(Value::as_str);
                let combo = profile::combo_of(p, slot, dial).ok_or_else(|| anyhow!("no such key"))??;
                if !keys::KEY_LIMIT.allow() {
                    bail!("too many key presses, slow down");
                }
                keys::press(&combo)?;
                Ok(Value::Null)
            }
            other => bail!("unknown action '{other}'"),
        }
    }
}

pub fn register(reg: &mut Registry) {
    reg.register_provider(Box::new(MediaFeed));
    reg.register_provider(Box::new(ArtFeed));
    reg.register_provider(Box::new(VolumeFeed));
    reg.register_provider(Box::new(SpectrumFeed));
    reg.register_provider(Box::new(LyricsFeed { cache: Mutex::new(None) }));
    reg.register_provider(Box::new(ClipboardFeed));
    reg.register_provider(Box::new(CommandFeed));
    reg.register_provider(Box::new(FgFeed));
    reg.register_action_handler(Box::new(Actions));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn widget(kind: &str, opts: Value) -> Widget {
        Widget {
            id: "w".into(),
            kind: kind.into(),
            options: opts.as_object().cloned().unwrap_or_default(),
            ..Widget::default()
        }
    }

    #[test]
    fn command_param_parsing() {
        assert_eq!(parse_command_param("30:echo a:b"), Some((30, "echo a:b")));
        assert_eq!(parse_command_param("1:x"), Some((5, "x")));
        assert_eq!(parse_command_param("x:y"), None);
        assert_eq!(parse_command_param("30:  "), None);
    }

    #[test]
    fn base64_vectors() {
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(b"fo"), "Zm8=");
    }

    #[test]
    fn mouse_requires_the_control_option() {
        let w = widget("trackpad", json!({}));
        assert!(mouse(&w, &json!({"op": "move", "dx": 1, "dy": 1})).is_err());
        let other = widget("button", json!({"control": true}));
        assert!(mouse(&other, &json!({"op": "move"})).is_err());
    }

    #[test]
    fn registration_has_no_duplicates() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.provider("spectrum").is_some());
        assert!(r.action_handler("shortcut.run").is_some());
    }

    #[test]
    fn catalogue_actions_are_all_handled() {
        let mut r = Registry::new();
        register(&mut r);
        crate::providers::deck_media::register(&mut r); // ten seconds back and forward
        for kind in ["media", "volume", "shortcuts", "button", "trackpad", "clipboard", "app-console"] {
            let def = rustbox_protocol::widget_def(kind).expect(kind);
            for a in &def.actions {
                assert!(r.action_handler(a).is_some(), "{kind}: {a}");
            }
            for f in &def.feeds {
                let name = f.split(':').next().unwrap();
                assert!(r.provider(name).is_some(), "{kind}: feed {name}");
            }
        }
    }

    #[test]
    fn unconfigured_actions_are_refused() {
        // Shortcuts that are not in the widget's own list can never run.
        let w = widget("shortcuts", json!({"items": ["A | keys:ctrl+a"]}));
        let items = exec::parse_items(&opt_lines(&w, "items"));
        assert_eq!(items.len(), 1);
        assert!(items.get(5).is_none());
    }
}
