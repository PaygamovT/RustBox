//! Self-update *check* (never an installer).
//!
//! The agent compares its own version with a release feed the user configured and reports the
//! result in `GET /api/info` (`update`) and in the editor header. Nothing is downloaded or run:
//! the person follows the link and installs by hand (or with `setup.ps1` / `setup.sh`).
//!
//! The feed URL is `RUSTBOX_UPDATE_FEED`, else `update.json` (`{"feed_url": "https://..."}`) in the
//! data directory, else none (the check is off). Accepted answers: `{ "version", "url", "notes" }`
//! or a GitHub-style release (`tag_name`, `html_url`, `body`).

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::UpdateInfo;
use serde_json::Value;

use crate::platform::HttpClient;

/// The version this binary was built as.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

static STATUS: Mutex<Option<UpdateInfo>> = Mutex::new(None);

/// What `/api/info` reports (`None` = no feed configured).
pub fn status() -> Option<UpdateInfo> {
    STATUS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set_status(s: Option<UpdateInfo>) {
    *STATUS.lock().unwrap_or_else(|e| e.into_inner()) = s;
}

/// Feed URL from the environment or `update.json`; only `https://` (or loopback `http://`) is accepted.
pub fn feed_url(data_dir: &Path, env: Option<String>) -> Option<String> {
    let raw = env.filter(|s| !s.trim().is_empty()).or_else(|| {
        let t = std::fs::read_to_string(data_dir.join("update.json")).ok()?;
        serde_json::from_str::<Value>(&t)
            .ok()?
            .get("feed_url")?
            .as_str()
            .map(str::to_string)
    })?;
    let u = raw.trim().to_string();
    let local = u.starts_with("http://127.0.0.1")
        || u.starts_with("http://localhost")
        || u.starts_with("http://[::1]");
    (u.starts_with("https://") || local).then_some(u)
}

/// `1.2.3`, `v1.2.3-beta.1` -> ([1,2,3], prerelease?). `None` when there is no numeric core.
pub fn parse_version(v: &str) -> Option<([u64; 3], bool)> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let (core, rest) = v.split_at(v.find(['-', '+']).unwrap_or(v.len()));
    let pre = rest.starts_with('-');
    let mut out = [0u64; 3];
    for (i, p) in core.split('.').enumerate() {
        if i >= 3 {
            break;
        }
        out[i] = p.parse().ok()?;
    }
    Some((out, pre))
}

/// Is `latest` newer than `current`? Unparsable versions are never "newer".
pub fn is_newer(current: &str, latest: &str) -> bool {
    match (parse_version(current), parse_version(latest)) {
        (Some((c, c_pre)), Some((l, l_pre))) => l > c || (l == c && c_pre && !l_pre),
        _ => false,
    }
}

fn clip(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Turns a feed answer into the status for `current`.
pub fn evaluate(current: &str, feed: &Value, now_ms: u64) -> Result<UpdateInfo> {
    let version = feed
        .get("version")
        .or_else(|| feed.get("tag_name"))
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("the feed has no version"))?;
    if parse_version(version).is_none() {
        bail!(
            "the feed version '{}' is not a version number",
            clip(version, 40)
        );
    }
    let url = feed
        .get("url")
        .or_else(|| feed.get("html_url"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let notes = feed
        .get("notes")
        .or_else(|| feed.get("body"))
        .and_then(Value::as_str)
        .unwrap_or("");
    Ok(UpdateInfo {
        available: is_newer(current, version),
        latest: version.trim().trim_start_matches(['v', 'V']).to_string(),
        // only web links are passed on (the editor makes it clickable)
        url: if url.starts_with("https://") {
            clip(url, 300)
        } else {
            String::new()
        },
        notes: clip(notes.trim(), 400),
        checked_at: now_ms,
        error: String::new(),
    })
}

/// One check against `url`; stores and returns the status.
pub fn check_once(url: &str, now_ms: u64) -> UpdateInfo {
    let http = HttpClient::new(Duration::from_secs(8));
    let r = http
        .get_json(url, &[("Accept", "application/json")])
        .and_then(|v| evaluate(CURRENT, &v, now_ms));
    let status = r.unwrap_or_else(|e| UpdateInfo {
        error: clip(&e.to_string(), 200),
        // keep what the last good check said
        ..status().unwrap_or_default()
    });
    set_status(Some(status.clone()));
    status
}

/// Checks 30 s after start, then every 24 h, on a background thread. Does nothing without a feed.
pub fn spawn_checker(data_dir: &Path) {
    let Some(url) = feed_url(data_dir, std::env::var("RUSTBOX_UPDATE_FEED").ok()) else {
        return;
    };
    set_status(Some(UpdateInfo::default()));
    let _ = std::thread::Builder::new()
        .name("update-check".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(30));
            loop {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                check_once(&url, now);
                std::thread::sleep(Duration::from_secs(24 * 3600));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v1.2.3"), Some(([1, 2, 3], false)));
        assert_eq!(parse_version("0.2"), Some(([0, 2, 0], false)));
        assert_eq!(parse_version("1.0.0-beta.1"), Some(([1, 0, 0], true)));
        assert_eq!(parse_version("1.0.0+build5"), Some(([1, 0, 0], false)));
        assert_eq!(parse_version("nightly"), None);
        assert!(is_newer("0.1.0", "0.1.1"));
        assert!(is_newer("0.9.0", "v0.10.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("1.0.0", "0.9.9"));
        assert!(is_newer("1.0.0-rc.1", "1.0.0"));
        assert!(!is_newer("1.0.0", "garbage"));
    }

    #[test]
    fn feed_shapes() {
        let a = evaluate(
            "0.1.0",
            &json!({ "version": "0.2.0", "url": "https://example.org/r", "notes": "Fixes" }),
            5,
        )
        .unwrap();
        assert!(a.available);
        assert_eq!(
            (a.latest.as_str(), a.url.as_str(), a.checked_at),
            ("0.2.0", "https://example.org/r", 5)
        );
        let gh = evaluate(
            "0.1.0",
            &json!({ "tag_name": "v0.1.0", "html_url": "javascript:alert(1)", "body": "x" }),
            1,
        )
        .unwrap();
        assert!(!gh.available);
        assert_eq!(gh.url, "", "non-https links are dropped");
        assert!(evaluate("0.1.0", &json!({ "name": "x" }), 1).is_err());
        assert!(evaluate("0.1.0", &json!({ "version": "soon" }), 1).is_err());
    }

    #[test]
    fn feed_url_sources() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(feed_url(d.path(), None), None, "default is off");
        std::fs::write(
            d.path().join("update.json"),
            r#"{"feed_url":"https://example.org/latest.json"}"#,
        )
        .unwrap();
        assert_eq!(
            feed_url(d.path(), None).as_deref(),
            Some("https://example.org/latest.json")
        );
        assert_eq!(
            feed_url(d.path(), Some("https://other.example/x".into())).as_deref(),
            Some("https://other.example/x")
        );
        assert_eq!(
            feed_url(d.path(), Some("http://evil.example/x".into())),
            None,
            "plain http only on loopback"
        );
        assert!(feed_url(d.path(), Some("http://127.0.0.1:9/x".into())).is_some());
    }

    #[test]
    fn check_against_a_local_feed() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            let body = r#"{"version":"99.0.0","url":"https://example.org/dl"}"#;
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        });
        let s = check_once(&format!("http://127.0.0.1:{port}/latest.json"), 42);
        t.join().unwrap();
        assert!(s.available && s.error.is_empty(), "{s:?}");
        assert_eq!(status().unwrap().latest, "99.0.0");
        set_status(None);
    }
}
