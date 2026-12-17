//! Small helpers shared by the ai-code providers.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::net::IpAddr;
use std::path::Path;
use std::time::SystemTime;

use serde_json::Value;

/// `2026-05-01T10:00:00Z` -> unix ms.
pub fn iso_ms(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s.trim())
        .ok()
        .map(|d| d.timestamp_millis())
}

/// Severity word of a usage percentage (same thresholds as the original).
pub fn severity(percent: f64) -> &'static str {
    if percent >= 95.0 {
        "critical"
    } else if percent >= 80.0 {
        "warning"
    } else {
        "normal"
    }
}

/// The last `max_bytes` of a file as text (cut at a line start when the file is longer).
pub fn tail_text(path: &Path, max_bytes: u64) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(max_bytes);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    f.take(max_bytes).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    if start > 0 {
        // the first line is probably cut in the middle
        return Some(text.split_once('\n').map(|(_, rest)| rest.to_string()).unwrap_or_default());
    }
    Some(text)
}

/// The first line of a file (at most `max_bytes` read).
pub fn head_line(path: &Path, max_bytes: u64) -> Option<String> {
    let f = File::open(path).ok()?;
    let mut buf = Vec::new();
    f.take(max_bytes).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    Some(text.lines().next()?.to_string())
}

/// Modification time of a path in unix ms.
pub fn mtime_ms(path: &Path) -> Option<i64> {
    let t = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(t.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_millis() as i64)
}

/// Percent-encode a query value.
pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A number from JSON as f64 (also numeric strings).
pub fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64().filter(|x| x.is_finite()),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|x| x.is_finite()),
        _ => None,
    }
}

/// Whether a host name or address is this computer or in a local network (plain http with a token
/// is only allowed there).
pub fn is_local_host(host: &str) -> bool {
    let host = host.trim_matches(|c| c == '[' || c == ']').trim_end_matches('.');
    if let Ok(ip) = host.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
            IpAddr::V6(v6) => {
                v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        };
    }
    let h = host.to_ascii_lowercase();
    h == "localhost"
        || h.ends_with(".localhost")
        || h.ends_with(".local")
        || h.ends_with(".lan")
        || h.ends_with(".internal")
        || h.ends_with(".home.arpa")
        || !h.contains('.')
}

/// Splits `scheme://host[:port]/path` into `(scheme, host, rest)`; `None` for anything that is
/// not a plain http(s) URL (no user info, no control characters).
pub fn split_url(url: &str) -> Option<(&str, &str)> {
    let url = url.trim();
    if url.chars().any(char::is_control) || url.contains(['@', ' ', '?', '#']) {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = rest.split('/').next()?;
    if host.is_empty() {
        return None;
    }
    let bare = if let Some(v6) = host.strip_prefix('[') {
        v6.split(']').next()?
    } else {
        host.split(':').next()?
    };
    Some((scheme, bare))
}

/// A forge/router base URL: validated, no trailing slash. Plain http only for local hosts when
/// `needs_local_for_http`.
pub fn clean_base(url: &str, local_only_http: bool) -> Option<String> {
    let (scheme, host) = split_url(url)?;
    if scheme == "http" && local_only_http && !is_local_host(host) {
        return None;
    }
    Some(url.trim().trim_end_matches('/').to_string())
}

/// `owner/name` with the characters GitHub allows.
pub fn valid_repo(s: &str) -> bool {
    let Some((o, n)) = s.split_once('/') else { return false };
    let ok = |p: &str| {
        !p.is_empty()
            && p.len() <= 100
            && p != "."
            && p != ".."
            && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    ok(o) && ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_hosts() {
        for h in ["127.0.0.1", "192.168.1.5", "10.1.2.3", "localhost", "nas", "git.home.arpa", "[::1]"] {
            assert!(is_local_host(h), "{h}");
        }
        for h in ["8.8.8.8", "example.com", "gitea.example.org"] {
            assert!(!is_local_host(h), "{h}");
        }
    }

    #[test]
    fn base_urls() {
        assert_eq!(clean_base("https://git.example.com/", true).unwrap(), "https://git.example.com");
        assert!(clean_base("http://git.example.com", true).is_none());
        assert_eq!(clean_base("http://127.0.0.1:3000", true).unwrap(), "http://127.0.0.1:3000");
        assert!(clean_base("https://user:pw@git.example.com", true).is_none());
        assert!(clean_base("ftp://x", true).is_none());
        assert!(clean_base("https://h.com/?a=1", true).is_none());
    }

    #[test]
    fn repo_names() {
        assert!(valid_repo("ersinkoc/phonebox"));
        assert!(!valid_repo("../etc"));
        assert!(!valid_repo("a/b/c"));
        assert!(!valid_repo("noslash"));
    }

    #[test]
    fn iso_and_severity() {
        assert_eq!(iso_ms("2026-01-01T00:00:00Z"), Some(1_767_225_600_000));
        assert_eq!(severity(85.0), "warning");
        assert_eq!(severity(10.0), "normal");
        assert_eq!(severity(99.0), "critical");
    }
}
