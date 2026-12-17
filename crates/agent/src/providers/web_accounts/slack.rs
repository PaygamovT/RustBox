//! `slack`: unread mentions and direct messages through a Slack app's user token (secret).
//! Needs the scopes `search:read`, `im:read`, `im:history`, `users:read`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use super::net::{require_secret, url_encode, Net};
use crate::platform::{Provider, ProviderCtx, Registry};

const MAX_DMS: usize = 6;

pub struct Slack {
    net: Net,
    base: String,
    names: Mutex<HashMap<String, String>>,
}

impl Slack {
    fn call(&self, token: &str, method: &str, query: &str) -> Result<Value> {
        let url = format!("{}/{method}?{query}", self.base);
        let v = self.net.get_json(&url, &[("Authorization", &format!("Bearer {token}"))])?;
        if v["ok"].as_bool() != Some(true) {
            let code: String = v["error"].as_str().unwrap_or("unknown").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(40).collect();
            bail!("Slack: {code}");
        }
        Ok(v)
    }

    fn user_name(&self, token: &str, id: &str) -> String {
        if let Some(n) = self.names.lock().unwrap().get(id) {
            return n.clone();
        }
        let name = self
            .call(token, "users.info", &format!("user={}", url_encode(id)))
            .ok()
            .and_then(|v| {
                let p = &v["user"]["profile"];
                p["display_name"].as_str().filter(|s| !s.is_empty()).or(v["user"]["real_name"].as_str()).map(str::to_string)
            })
            .unwrap_or_else(|| id.to_string());
        self.names.lock().unwrap().insert(id.to_string(), name.clone());
        name
    }
}

fn clip(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

impl Provider for Slack {
    fn name(&self) -> &'static str {
        "slack"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(60)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let token = require_secret(&ctx.secrets, param.ok_or_else(|| anyhow!("no token"))?)?;
        let me = self.call(&token, "auth.test", "")?;
        let uid = me["user_id"].as_str().ok_or_else(|| anyhow!("Slack: no user id"))?.to_string();
        let mut items = Vec::new();
        if let Ok(s) = self.call(&token, "search.messages", &format!("query={}&count=8&sort=timestamp", url_encode(&format!("<@{uid}>")))) {
            for m in s["messages"]["matches"].as_array().into_iter().flatten() {
                items.push(json!({
                    "kind": "mention",
                    "who": m["username"].as_str().unwrap_or("?"),
                    "where": m["channel"]["name"].as_str().map(|n| format!("#{n}")).unwrap_or_default(),
                    "text": clip(m["text"].as_str().unwrap_or(""), 200),
                    "ts": m["ts"].as_str().and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0),
                }));
            }
        }
        let mut unread_dms = 0u64;
        if let Ok(c) = self.call(&token, "users.conversations", "types=im&limit=30&exclude_archived=true") {
            for ch in c["channels"].as_array().into_iter().flatten().take(MAX_DMS) {
                let Some(id) = ch["id"].as_str() else { continue };
                let n = self.call(&token, "conversations.info", &format!("channel={}", url_encode(id))).map(|v| v["channel"]["unread_count_display"].as_u64().unwrap_or(0)).unwrap_or(0);
                if n == 0 {
                    continue;
                }
                unread_dms += n;
                let last = self.call(&token, "conversations.history", &format!("channel={}&limit=1", url_encode(id))).ok();
                let msg = last.as_ref().and_then(|v| v["messages"].get(0)).cloned().unwrap_or(Value::Null);
                let who = ch["user"].as_str().map(|u| self.user_name(&token, u)).unwrap_or_else(|| "?".into());
                items.push(json!({
                    "kind": "dm",
                    "who": who,
                    "where": "DM",
                    "count": n,
                    "text": clip(msg["text"].as_str().unwrap_or(""), 200),
                    "ts": msg["ts"].as_str().and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0),
                }));
            }
        }
        items.sort_by(|a, b| b["ts"].as_f64().partial_cmp(&a["ts"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
        let mentions = items.iter().filter(|i| i["kind"] == "mention").count();
        Ok(json!({ "team": me["team"].as_str().unwrap_or(""), "mentions": mentions, "dms": unread_dms, "items": items }))
    }
}

pub fn register(reg: &mut Registry) {
    // `RUSTBOX_SLACK_API` points the widget at a stand-in server (local testing only).
    let base = std::env::var("RUSTBOX_SLACK_API").unwrap_or_else(|_| "https://slack.com/api".into());
    register_with(reg, &base);
}

pub fn register_with(reg: &mut Registry, base: &str) {
    reg.register_provider(Box::new(Slack { net: Net::default(), base: base.trim_end_matches('/').into(), names: Mutex::default() }));
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;
    use crate::platform::{MemSecretStore, SecretStore};
    use std::sync::Arc;

    #[test]
    fn mentions_and_unread_dms() {
        let base = serve(|r| {
            if r.header("authorization") != Some("Bearer xoxp-secret") {
                return json(json!({"ok": false, "error": "invalid_auth"}));
            }
            let m = r.path.split('?').next().unwrap();
            match m {
                "/auth.test" => json(json!({"ok": true, "user_id": "U1", "team": "Acme"})),
                "/search.messages" => {
                    assert!(r.path.contains("query=%3C%40U1%3E"), "{}", r.path);
                    json(json!({"ok": true, "messages": {"matches": [{"username": "bob", "channel": {"name": "dev"}, "text": "hey <@U1> look", "ts": "1760000100.0001"}]}}))
                }
                "/users.conversations" => json(json!({"ok": true, "channels": [{"id": "D1", "user": "U2"}, {"id": "D2", "user": "U3"}]})),
                "/conversations.info" => json(json!({"ok": true, "channel": {"unread_count_display": if r.path.contains("D1") { 2 } else { 0 }}})),
                "/conversations.history" => json(json!({"ok": true, "messages": [{"text": "ping", "ts": "1760000200.0"}]})),
                "/users.info" => json(json!({"ok": true, "user": {"real_name": "Alice A", "profile": {"display_name": ""}}})),
                _ => json(json!({"ok": false, "error": "unknown_method"})),
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemSecretStore::new());
        secrets.set("slack_token", Some("xoxp-secret".into())).unwrap();
        let c = ctx(dir.path(), secrets.clone());
        let mut reg = Registry::new();
        register_with(&mut reg, &base);
        let v = reg.provider("slack").unwrap().sample(&c, Some("slack_token")).unwrap();
        assert_eq!((v["mentions"].as_u64(), v["dms"].as_u64()), (Some(1), Some(2)));
        assert_eq!(v["items"][0]["who"], "Alice A");
        assert_eq!(v["items"][1]["where"], "#dev");
        secrets.set("slack_token", Some("bad".into())).unwrap();
        let e = reg.provider("slack").unwrap().sample(&c, Some("slack_token")).unwrap_err().to_string();
        assert!(e.contains("invalid_auth") && !e.contains("bad"));
        assert!(reg.provider("slack").unwrap().sample(&c, Some("missing")).is_err());
    }
}
