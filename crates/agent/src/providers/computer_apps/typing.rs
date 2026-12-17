//! Dictation: text and a few editing keys typed into the app in front (Windows `SendInput`).
//!
//! Safety (same rules as the original): off unless the widget's own `control` option is on, the
//! text loses its control characters (a line break would be Enter, which sends chat messages),
//! Enter only with the `enter` option, the key row only with `keys`, only editing keys and the
//! ctrl/alt/shift modifiers (never the Windows key), one request at a time, nothing is logged.

use std::sync::{Arc, Mutex};

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::Value;

use crate::platform::{ActionHandler, ProviderCtx};

pub const MAX_CHARS: usize = 1000;
const KEYS: &[&str] = &["enter", "backspace", "esc", "tab", "up", "down", "left", "right"];
const MODS: &[&str] = &["ctrl", "alt", "shift"];

/// One line of plain text: control characters become spaces, runs of spaces one, at most [`MAX_CHARS`].
pub fn clean(text: &str) -> String {
    let spaced: String = text.chars().map(|c| if c.is_control() || c == '\u{2028}' || c == '\u{2029}' { ' ' } else { c }).collect();
    let line = spaced.split(' ').filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    line.chars().take(MAX_CHARS).collect()
}

/// `["ctrl", "shift", "left"]` (modifiers first) or `None` for anything not allowed.
pub fn combo(key: &str, mods: &str) -> Option<Vec<String>> {
    if !KEYS.contains(&key) {
        return None;
    }
    let held: Vec<&str> = mods.split(',').map(str::trim).filter(|m| !m.is_empty()).collect();
    if held.iter().any(|m| !MODS.contains(m)) {
        return None;
    }
    let mut seen = held.clone();
    seen.sort_unstable();
    seen.dedup();
    if seen.len() != held.len() {
        return None;
    }
    Some(held.into_iter().chain([key]).map(String::from).collect())
}

type TypeFn = dyn Fn(&str) -> Result<()> + Send + Sync;
type KeyFn = dyn Fn(&[String]) -> Result<()> + Send + Sync;

pub struct Dictate {
    type_text: Arc<TypeFn>,
    press: Arc<KeyFn>,
    busy: Mutex<()>,
}

impl Dictate {
    pub fn system() -> Dictate {
        Dictate { type_text: Arc::new(sys::type_text), press: Arc::new(sys::press), busy: Mutex::new(()) }
    }
    #[cfg(test)]
    pub fn with(type_text: Arc<TypeFn>, press: Arc<KeyFn>) -> Dictate {
        Dictate { type_text, press, busy: Mutex::new(()) }
    }
}

fn opt(w: &Widget, k: &str) -> bool {
    w.options.get(k).and_then(Value::as_bool) == Some(true)
}

impl ActionHandler for Dictate {
    fn actions(&self) -> &'static [&'static str] {
        &["dictate.type", "dictate.key"]
    }
    fn handle(&self, _ctx: &ProviderCtx, w: &Widget, action: &str, args: &Value) -> Result<Value> {
        if w.kind != "dictate" || !opt(w, "control") {
            bail!("typing is off: turn on \"Type the text on the computer\" in the dictation widget's settings");
        }
        let _guard = self.busy.try_lock().map_err(|_| anyhow!("still typing the previous text"))?;
        match action {
            "dictate.type" => {
                let raw = args["text"].as_str().unwrap_or("");
                if raw.chars().count() > MAX_CHARS * 2 {
                    bail!("the text is too long");
                }
                let line = clean(raw);
                if line.is_empty() {
                    bail!("nothing to type");
                }
                let enter = opt(w, "enter");
                (self.type_text)(&if enter { line } else { format!("{line} ") })?;
                if enter {
                    (self.press)(&["enter".to_string()])?;
                }
            }
            _ => {
                if !opt(w, "keys") {
                    bail!("the key row is turned off in the widget's settings");
                }
                let c = combo(args["key"].as_str().unwrap_or(""), args["mods"].as_str().unwrap_or(""))
                    .ok_or_else(|| anyhow!("not a key the dictation widget can press"))?;
                (self.press)(&c)?;
            }
        }
        Ok(Value::Null)
    }
}

#[cfg(windows)]
mod sys {
    use anyhow::{bail, Result};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VIRTUAL_KEY,
    };

    fn vk(name: &str) -> Option<u16> {
        Some(match name {
            "enter" => 0x0D,
            "backspace" => 0x08,
            "esc" => 0x1B,
            "tab" => 0x09,
            "left" => 0x25,
            "up" => 0x26,
            "right" => 0x27,
            "down" => 0x28,
            "shift" => 0x10,
            "ctrl" => 0x11,
            "alt" => 0x12,
            _ => return None,
        })
    }

    fn key(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
        }
    }

    fn send(v: &[INPUT]) -> Result<()> {
        let n = unsafe { SendInput(v, std::mem::size_of::<INPUT>() as i32) };
        if n as usize != v.len() {
            bail!("the computer refused the input (an app running as administrator ignores it)");
        }
        Ok(())
    }

    pub fn type_text(text: &str) -> Result<()> {
        for chunk in text.encode_utf16().collect::<Vec<u16>>().chunks(32) {
            let mut v = Vec::new();
            for u in chunk {
                v.push(key(0, *u, KEYEVENTF_UNICODE));
                v.push(key(0, *u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
            }
            send(&v)?;
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Ok(())
    }

    pub fn press(combo: &[String]) -> Result<()> {
        let codes: Option<Vec<u16>> = combo.iter().map(|k| vk(k)).collect();
        let codes = codes.ok_or_else(|| anyhow::anyhow!("unknown key"))?;
        let mut v: Vec<INPUT> = codes.iter().map(|c| key(*c, 0, KEYBD_EVENT_FLAGS(0))).collect();
        v.extend(codes.iter().rev().map(|c| key(*c, 0, KEYEVENTF_KEYUP)));
        send(&v)
    }
}

#[cfg(not(windows))]
mod sys {
    use anyhow::{bail, Result};
    pub fn type_text(_: &str) -> Result<()> {
        bail!("typing on the computer is only supported on Windows")
    }
    pub fn press(_: &[String]) -> Result<()> {
        bail!("typing on the computer is only supported on Windows")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{HttpClient, MemSecretStore, WidgetDataStore};
    use crate::server::ManualClock;
    use serde_json::json;

    fn ctx() -> ProviderCtx {
        let dir = std::env::temp_dir();
        ProviderCtx {
            secrets: Arc::new(MemSecretStore::new()),
            data_dir: dir.clone(),
            widget_data: Arc::new(WidgetDataStore::open(dir.join("rb-type-test")).unwrap()),
            http: HttpClient::default(),
            clock: Arc::new(ManualClock::new(1)),
        }
    }

    #[test]
    fn clean_removes_line_breaks_and_limits() {
        assert_eq!(clean("hello\r\n  world\t!"), "hello world !");
        assert_eq!(clean(&"x".repeat(5000)).len(), MAX_CHARS);
        assert_eq!(clean("\n\n"), "");
    }

    #[test]
    fn combos_allow_only_editing_keys() {
        assert_eq!(combo("left", "ctrl,shift").unwrap(), ["ctrl", "shift", "left"]);
        assert!(combo("f4", "alt").is_none());
        assert!(combo("a", "").is_none());
        assert!(combo("enter", "win").is_none());
        assert!(combo("enter", "ctrl,ctrl").is_none());
    }

    #[test]
    fn handler_checks_options_and_records_calls() {
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let (l1, l2) = (log.clone(), log.clone());
        let d = Dictate::with(
            Arc::new(move |t| {
                l1.lock().unwrap().push(format!("type:{t}"));
                Ok(())
            }),
            Arc::new(move |k| {
                l2.lock().unwrap().push(format!("key:{}", k.join("+")));
                Ok(())
            }),
        );
        let mut w = Widget { kind: "dictate".into(), ..Widget::default() };
        let c = ctx();
        assert!(d.handle(&c, &w, "dictate.type", &json!({ "text": "hi" })).is_err());
        w.options.insert("control".into(), json!(true));
        d.handle(&c, &w, "dictate.type", &json!({ "text": "hi\nthere" })).unwrap();
        assert!(d.handle(&c, &w, "dictate.type", &json!({ "text": "\n" })).is_err());
        assert!(d.handle(&c, &w, "dictate.key", &json!({ "key": "enter" })).is_err(), "keys option is off");
        w.options.insert("keys".into(), json!(true));
        w.options.insert("enter".into(), json!(true));
        d.handle(&c, &w, "dictate.key", &json!({ "key": "left", "mods": "shift" })).unwrap();
        assert!(d.handle(&c, &w, "dictate.key", &json!({ "key": "f4", "mods": "alt" })).is_err());
        d.handle(&c, &w, "dictate.type", &json!({ "text": "done" })).unwrap();
        assert_eq!(*log.lock().unwrap(), ["type:hi there ", "key:shift+left", "type:done", "key:enter"]);
        w.kind = "button".into();
        assert!(d.handle(&c, &w, "dictate.type", &json!({ "text": "x" })).is_err());
    }
}
