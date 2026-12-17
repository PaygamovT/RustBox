//! "On air" signals: is the microphone or camera in use (feed `onair`), and the in-memory pushed
//! values (feed `rulepush:<key>`) that rules switch.
//!
//! Windows reads the privacy consent store (`CapabilityAccessManager`): an app that is using the
//! device has `LastUsedTimeStart` set and `LastUsedTimeStop` = 0. Linux reads ALSA capture
//! streams (microphone only). Other systems answer `supported: false`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};

use crate::platform::{Provider, ProviderCtx};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Device {
    pub supported: bool,
    pub active: bool,
    pub apps: Vec<String>,
}

impl Device {
    fn json(&self) -> Value {
        json!({ "supported": self.supported, "active": self.active, "apps": self.apps })
    }
}

/// Apps that currently use a device, from `reg query <consent key> /s` output.
pub fn parse_consent(out: &str) -> Vec<String> {
    let mut apps = Vec::new();
    let (mut key, mut start, mut stop): (String, u64, Option<u64>) = (String::new(), 0, None);
    let flush = |key: &str, start: u64, stop: Option<u64>, apps: &mut Vec<String>| {
        if !key.is_empty() && start != 0 && stop == Some(0) {
            let leaf = key.rsplit('\\').next().unwrap_or(key);
            let name = leaf.rsplit('#').next().unwrap_or(leaf).to_string();
            if !name.is_empty() && !apps.contains(&name) {
                apps.push(name);
            }
        }
    };
    for line in out.lines() {
        let l = line.trim();
        if l.starts_with("HKEY_") {
            flush(&key, start, stop, &mut apps);
            key = l.to_string();
            start = 0;
            stop = None;
        } else if let Some((name, rest)) = l.split_once("REG_QWORD") {
            let v = rest.trim().trim_start_matches("0x");
            let v = u64::from_str_radix(v, 16).unwrap_or(0);
            match name.trim() {
                "LastUsedTimeStart" => start = v,
                "LastUsedTimeStop" => stop = Some(v),
                _ => {}
            }
        }
    }
    flush(&key, start, stop, &mut apps);
    apps
}

#[cfg(windows)]
fn consent(kind: &str) -> Device {
    use std::os::windows::process::CommandExt;
    let key = format!(r"HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\{kind}");
    let out = std::process::Command::new("reg").args(["query", &key, "/s"]).creation_flags(0x0800_0000).output();
    match out {
        Ok(o) => {
            let apps = parse_consent(&String::from_utf8_lossy(&o.stdout));
            Device { supported: true, active: !apps.is_empty(), apps }
        }
        Err(_) => Device::default(),
    }
}

/// `true` when any `status` file of the capture streams says RUNNING.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn alsa_running(status_files: &[String]) -> bool {
    status_files.iter().any(|s| s.lines().any(|l| l.trim() == "state: RUNNING"))
}

pub fn mic() -> Device {
    #[cfg(windows)]
    {
        consent("microphone")
    }
    #[cfg(target_os = "linux")]
    {
        let mut files = Vec::new();
        if let Ok(cards) = std::fs::read_dir("/proc/asound") {
            for c in cards.flatten().filter(|c| c.file_name().to_string_lossy().starts_with("card")) {
                for p in std::fs::read_dir(c.path()).into_iter().flatten().flatten().filter(|p| p.file_name().to_string_lossy().ends_with('c')) {
                    for s in std::fs::read_dir(p.path()).into_iter().flatten().flatten() {
                        if let Ok(t) = std::fs::read_to_string(s.path().join("status")) {
                            files.push(t);
                        }
                    }
                }
            }
        }
        Device { supported: true, active: alsa_running(&files), apps: Vec::new() }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Device::default()
    }
}

pub fn camera() -> Device {
    #[cfg(windows)]
    {
        consent("webcam")
    }
    #[cfg(not(windows))]
    {
        Device::default()
    }
}

pub struct OnAirFeed;

impl Provider for OnAirFeed {
    fn name(&self) -> &'static str {
        "onair"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(2)
    }
    fn sample(&self, _ctx: &ProviderCtx, _param: Option<&str>) -> Result<Value> {
        Ok(json!({ "mic": mic().json(), "camera": camera().json() }))
    }
}

// ---------------------------------------------------------------- pushed values

fn store() -> &'static Mutex<HashMap<String, bool>> {
    static S: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    S.get_or_init(Mutex::default)
}

/// Valid push key: 1-32 chars of `[A-Za-z0-9_.-]`.
pub fn valid_key(k: &str) -> bool {
    !k.is_empty() && k.len() <= 32 && k.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

pub fn push_set(key: &str, on: bool) {
    if valid_key(key) {
        let mut s = store().lock().unwrap();
        if s.len() < 64 || s.contains_key(key) {
            s.insert(key.to_string(), on);
        }
    }
}

pub fn push_get(key: &str) -> bool {
    store().lock().unwrap().get(key).copied().unwrap_or(false)
}

pub struct PushFeed;

impl Provider for PushFeed {
    fn name(&self) -> &'static str {
        "rulepush"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, _ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let key = param.unwrap_or("");
        Ok(json!({ "key": key, "on": push_get(key) }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\r\nHKEY_CURRENT_USER\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone\r\n    Value    REG_SZ    Allow\r\n\r\n\
HKEY_CURRENT_USER\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone\\NonPackaged\\C:#Program Files#Zoom#bin#Zoom.exe\r\n    Value    REG_SZ    Allow\r\n    LastUsedTimeStart    REG_QWORD    0x1d9f0a0b1c2d3e4f\r\n    LastUsedTimeStop    REG_QWORD    0x0\r\n\r\n\
HKEY_CURRENT_USER\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone\\NonPackaged\\C:#Old#old.exe\r\n    LastUsedTimeStart    REG_QWORD    0x1d9f0a0b1c2d3e4f\r\n    LastUsedTimeStop    REG_QWORD    0x1d9f0a0b1c2d9999\r\n\r\n\
HKEY_CURRENT_USER\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone\\Microsoft.WindowsCamera_8wekyb3d8bbwe\r\n    LastUsedTimeStart    REG_QWORD    0x5\r\n    LastUsedTimeStop    REG_QWORD    0x0\r\n";

    #[test]
    fn consent_store_lists_only_apps_in_use() {
        assert_eq!(parse_consent(SAMPLE), ["Zoom.exe", "Microsoft.WindowsCamera_8wekyb3d8bbwe"]);
        assert!(parse_consent("").is_empty());
        assert!(parse_consent("garbage\nREG_QWORD").is_empty());
    }

    #[test]
    fn alsa_state() {
        assert!(alsa_running(&["state: RUNNING\nowner_pid: 1".into()]));
        assert!(!alsa_running(&["closed".into(), "state: PREPARED".into()]));
    }

    #[test]
    fn push_values_are_validated() {
        push_set("onair-test", true);
        assert!(push_get("onair-test"));
        push_set("onair-test", false);
        assert!(!push_get("onair-test"));
        push_set("bad key!", true);
        assert!(!push_get("bad key!"));
    }
}
