//! `push` feed: values sent with `POST /api/push/<key>` (kept in memory) or the messages of an
//! ntfy topic (`ntfy://server/topic`, `ntfy+http://...` for plain HTTP).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use super::safe::SafeHttp;
use crate::platform::{Provider, ProviderCtx, Registry};

pub const MAX_KEYS: usize = 64;
pub const MAX_BYTES: usize = 16 * 1024;

struct Slot {
    data: Value,
    at: u64,
    expires: Option<u64>,
}

fn store() -> &'static Mutex<HashMap<String, Slot>> {
    static S: OnceLock<Mutex<HashMap<String, Slot>>> = OnceLock::new();
    S.get_or_init(Mutex::default)
}

pub fn valid_key(key: &str) -> bool {
    crate::platform::valid_secret_name(key) // same alphabet: 1-64 of [A-Za-z0-9_.-]
}

/// Store a pushed value (used by `POST /api/push/<key>`). `ttl_secs` makes it expire.
pub fn set(key: &str, data: Value, ttl_secs: Option<u64>, now_ms: u64) -> Result<()> {
    if !valid_key(key) {
        bail!("the key must be 1-64 characters of letters, digits, _ . -");
    }
    if data.to_string().len() > MAX_BYTES {
        bail!("the value is larger than {} KiB", MAX_BYTES / 1024);
    }
    let mut m = store().lock().unwrap();
    m.retain(|_, s| s.expires.is_none_or(|e| e > now_ms));
    if !m.contains_key(key) && m.len() >= MAX_KEYS {
        bail!("too many push keys");
    }
    let expires = ttl_secs.filter(|t| *t > 0).map(|t| now_ms + t.min(30 * 86_400) * 1000);
    m.insert(key.to_string(), Slot { data, at: now_ms, expires });
    Ok(())
}

/// Body of `POST /api/push/<key>`: JSON when it parses, otherwise the text itself.
pub fn parse_body(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(body).trim().to_string()))
}

pub fn register(reg: &mut Registry) {
    reg.register_provider(Box::new(Push { http: SafeHttp::new(Duration::from_secs(7)) }));
}

struct Push {
    http: SafeHttp,
}

/// `ntfy://host/topic` -> `https://host/topic/json?...`; `ntfy+http://` -> plain HTTP.
pub fn ntfy_url(key: &str) -> Option<String> {
    let (scheme, rest) = if let Some(r) = key.strip_prefix("ntfy://") {
        ("https", r)
    } else {
        ("http", key.strip_prefix("ntfy+http://")?)
    };
    let (host, topic) = rest.split_once('/')?;
    let topic = topic.trim_matches('/');
    (!host.is_empty() && !topic.is_empty() && !topic.contains('/')).then(|| format!("{scheme}://{host}/{topic}/json?poll=1&since=12h"))
}

/// Newest-first messages of an ntfy `json` poll answer (one JSON object per line).
pub fn parse_ntfy(body: &str) -> Value {
    let mut msgs: Vec<Value> = body
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e["event"] == "message")
        .map(|e| {
            json!({ "title": e["title"].as_str().unwrap_or(""), "message": e["message"].as_str().unwrap_or(""),
                    "priority": e["priority"].as_i64().unwrap_or(3), "tags": e["tags"].clone(),
                    "time": e["time"].as_i64().map(|t| t * 1000) })
        })
        .collect();
    msgs.reverse();
    msgs.truncate(20);
    json!({ "messages": msgs })
}

impl Provider for Push {
    fn name(&self) -> &'static str {
        "push"
    }
    fn interval(&self, param: Option<&str>) -> Duration {
        if param.is_some_and(|p| p.starts_with("ntfy")) {
            Duration::from_secs(10)
        } else {
            Duration::from_secs(1)
        }
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let key = param.ok_or_else(|| anyhow!("no key"))?.trim();
        if key.starts_with("ntfy") {
            let url = ntfy_url(key).ok_or_else(|| anyhow!("use ntfy://server/topic"))?;
            let auth = ctx.secrets.get("ntfy_token").map(|t| format!("Bearer {t}"));
            let mut headers = Vec::new();
            if let Some(a) = &auth {
                headers.push(("Authorization", a.as_str()));
            }
            let r = self.http.get(&url, &headers, 256 * 1024)?;
            if !(200..300).contains(&r.status) {
                bail!("ntfy answered HTTP {}", r.status);
            }
            let data = parse_ntfy(&r.text());
            let at = data["messages"][0]["time"].as_u64();
            return Ok(json!({ "source": "ntfy", "data": data, "at": at }));
        }
        if !valid_key(key) {
            bail!("the key must be 1-64 characters of letters, digits, _ . -");
        }
        let now = ctx.clock.now_ms();
        let m = store().lock().unwrap();
        Ok(match m.get(key).filter(|s| s.expires.is_none_or(|e| e > now)) {
            Some(s) => json!({ "source": "push", "data": s.data, "at": s.at }),
            None => json!({ "source": "push", "data": Value::Null, "at": Value::Null }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::web_public::testutil::{ctx, serve};

    #[test]
    fn push_store_rules() {
        assert!(set("../x", json!(1), None, 1).is_err());
        assert!(set("k-big", json!("x".repeat(MAX_BYTES)), None, 1).is_err());
        set("t-plain", json!({"value": 5}), None, 10).unwrap();
        set("t-ttl", json!(7), Some(1), 10).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path()); // clock = 1_700_000_000_000
        let p = Push { http: SafeHttp::new(Duration::from_secs(2)) };
        let d = p.sample(&c, Some("t-plain")).unwrap();
        assert_eq!((d["data"]["value"].as_i64(), d["at"].as_u64()), (Some(5), Some(10)));
        assert!(p.sample(&c, Some("t-ttl")).unwrap()["data"].is_null()); // long expired
        assert!(p.sample(&c, Some("t-none")).unwrap()["data"].is_null());
        assert!(p.sample(&c, Some("bad key")).is_err());
        assert_eq!(parse_body(b"{\"a\":1}"), json!({"a": 1}));
        assert_eq!(parse_body(b" 42\n"), json!(42));
        assert_eq!(parse_body(b"hello world"), json!("hello world"));
    }

    #[test]
    fn ntfy_topic_polling_with_token() {
        let base = serve(|p, req| {
            assert!(p.starts_with("/alerts/json?poll=1"), "{p}");
            assert!(req.contains("Bearer tk_secret"), "token header missing");
            let lines = [
                json!({"id": "a", "time": 100, "event": "open"}),
                json!({"id": "b", "time": 101, "event": "message", "message": "disk full", "title": "NAS", "priority": 4, "tags": ["warning"]}),
                json!({"id": "c", "time": 102, "event": "message", "message": "ok again"}),
            ];
            (200, "application/x-ndjson", lines.iter().map(Value::to_string).collect::<Vec<_>>().join("\n").into_bytes())
        });
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path());
        c.secrets.set("ntfy_token", Some("tk_secret".into())).unwrap();
        let key = base.replace("http://", "ntfy+http://") + "/alerts";
        let d = Push { http: SafeHttp::new(Duration::from_secs(5)) }.sample(&c, Some(&key)).unwrap();
        let m = d["data"]["messages"].as_array().unwrap();
        assert_eq!((m.len(), m[0]["message"].as_str(), m[1]["title"].as_str()), (2, Some("ok again"), Some("NAS")));
        assert_eq!(d["at"], 102_000);
        assert!(!d.to_string().contains("tk_secret"));
        assert_eq!(ntfy_url("ntfy://ntfy.sh/mytopic").unwrap(), "https://ntfy.sh/mytopic/json?poll=1&since=12h");
        assert!(ntfy_url("ntfy://ntfy.sh/").is_none() && ntfy_url("ntfy://a/b/c").is_none());
    }
}
