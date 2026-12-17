//! `trello`: your open cards by due date (read-only) and `trello.open` (opens a card in the
//! browser of this PC). Key and token are secrets, sent in the Authorization header.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use super::net::{require_secret, Net};
use super::opt_bool;
use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};

type Cards = Arc<Mutex<HashMap<String, String>>>;
type Opener = Arc<dyn Fn(&str) -> Result<()> + Send + Sync>;

struct Feed {
    net: Net,
    base: String,
    cards: Cards,
}

impl Provider for Feed {
    fn name(&self) -> &'static str {
        "trello"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(120)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let p = super::net::parts(param, 2)?;
        let key = require_secret(&ctx.secrets, p[0])?;
        let token = require_secret(&ctx.secrets, p[1])?;
        let auth = format!("OAuth oauth_consumer_key=\"{key}\", oauth_token=\"{token}\"");
        let url = format!(
            "{}/members/me/cards?filter=open&fields=name,due,dueComplete,shortUrl,idBoard,idList,labels&board=true&board_fields=name&list=true&list_fields=name",
            self.base
        );
        let raw = self.net.get_json(&url, &[("Authorization", &auth)])?;
        let arr = raw.as_array().ok_or_else(|| anyhow!("unexpected answer"))?;
        let mut cards: Vec<Value> = arr
            .iter()
            .filter_map(|c| {
                let id = c["id"].as_str()?;
                Some(json!({
                    "id": id,
                    "name": c["name"].as_str().unwrap_or("").chars().take(120).collect::<String>(),
                    "due": c["due"].as_str(),
                    "done": c["dueComplete"].as_bool().unwrap_or(false),
                    "board": c["board"]["name"].as_str().unwrap_or(""),
                    "list": c["list"]["name"].as_str().unwrap_or(""),
                    "labels": c["labels"].as_array().map(|l| l.iter().take(4).map(|x| json!({"name": x["name"].as_str().unwrap_or(""), "color": x["color"].as_str().unwrap_or("")})).collect::<Vec<_>>()).unwrap_or_default(),
                    "url": c["shortUrl"].as_str().unwrap_or(""),
                }))
            })
            .collect();
        // ISO timestamps sort as text; cards without a due date go last.
        cards.sort_by(|a, b| match (a["due"].as_str(), b["due"].as_str()) {
            (Some(x), Some(y)) => x.cmp(y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            _ => std::cmp::Ordering::Equal,
        });
        cards.truncate(60);
        *self.cards.lock().unwrap() = cards
            .iter()
            .filter_map(|c| Some((c["id"].as_str()?.to_string(), c["url"].as_str()?.to_string())))
            .collect();
        Ok(json!({ "cards": cards }))
    }
}

struct Open {
    cards: Cards,
    opener: Opener,
}

impl ActionHandler for Open {
    fn actions(&self) -> &'static [&'static str] {
        &["trello.open"]
    }
    fn handle(&self, _: &ProviderCtx, w: &Widget, _a: &str, args: &Value) -> Result<Value> {
        if !opt_bool(w, "open", false) {
            bail!("opening cards on the PC is turned off for this widget");
        }
        let id = args["id"].as_str().ok_or_else(|| anyhow!("id is missing"))?;
        let url = self.cards.lock().unwrap().get(id).cloned().ok_or_else(|| anyhow!("unknown card"))?;
        if !url.starts_with("https://trello.com/c/") || url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"') {
            bail!("the card has no valid address");
        }
        (self.opener)(&url)?;
        Ok(Value::Null)
    }
}

/// Open an `https://trello.com/c/...` address with the system's default browser.
fn system_open(url: &str) -> Result<()> {
    use std::process::Command;
    let mut cmd;
    #[cfg(windows)]
    {
        cmd = Command::new("rundll32");
        cmd.args(["url.dll,FileProtocolHandler", url]);
    }
    #[cfg(target_os = "macos")]
    {
        cmd = Command::new("open");
        cmd.arg(url);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        cmd = Command::new("xdg-open");
        cmd.arg(url);
    }
    cmd.spawn().map(|_| ()).map_err(|_| anyhow!("cannot open the browser"))
}

pub fn register(reg: &mut Registry) {
    // `RUSTBOX_TRELLO_API` points the widget at a stand-in server (local testing only).
    let base = std::env::var("RUSTBOX_TRELLO_API").unwrap_or_else(|_| "https://api.trello.com/1".into());
    register_with(reg, &base, Arc::new(system_open));
}

fn register_with(reg: &mut Registry, base: &str, opener: Opener) {
    let cards: Cards = Arc::default();
    reg.register_provider(Box::new(Feed { net: Net::default(), base: base.trim_end_matches('/').into(), cards: cards.clone() }));
    reg.register_action_handler(Box::new(Open { cards, opener }));
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;
    use crate::platform::{MemSecretStore, SecretStore};

    #[test]
    fn cards_sorted_by_due_and_open_is_validated() {
        let base = serve(|r| {
            assert!(r.path.starts_with("/members/me/cards"));
            assert!(!r.path.contains("KEY1") && !r.path.contains("TOK1"), "credentials must not be in the URL");
            if r.header("authorization") != Some("OAuth oauth_consumer_key=\"KEY1\", oauth_token=\"TOK1\"") {
                return status(401);
            }
            json(json!([
                {"id": "c3", "name": "No due", "board": {"name": "B"}, "list": {"name": "L"}, "labels": [], "shortUrl": "https://trello.com/c/c3"},
                {"id": "c2", "name": "Later", "due": "2026-12-30T10:00:00.000Z", "dueComplete": false, "board": {"name": "B"}, "list": {"name": "Doing"}, "labels": [{"name": "x", "color": "red"}], "shortUrl": "https://trello.com/c/c2"},
                {"id": "c1", "name": "Soon", "due": "2026-12-19T10:00:00.000Z", "dueComplete": true, "board": {"name": "B"}, "list": {"name": "Todo"}, "labels": [], "shortUrl": "https://evil.example/c1"}
            ]))
        });
        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemSecretStore::new());
        secrets.set("k", Some("KEY1".into())).unwrap();
        secrets.set("t", Some("TOK1".into())).unwrap();
        let c = ctx(dir.path(), secrets);
        let opened = Arc::new(Mutex::new(Vec::new()));
        let o2 = opened.clone();
        let mut reg = Registry::new();
        register_with(&mut reg, &base, Arc::new(move |u| { o2.lock().unwrap().push(u.to_string()); Ok(()) }));
        let v = reg.provider("trello").unwrap().sample(&c, Some("k|t")).unwrap();
        let ids: Vec<_> = v["cards"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["c1", "c2", "c3"]);
        assert_eq!(v["cards"][0]["done"], true);
        let h = reg.action_handler("trello.open").unwrap();
        let on = widget("trello", json!({"open": true}));
        h.handle(&c, &on, "trello.open", &json!({"id": "c2"})).unwrap();
        assert!(h.handle(&c, &on, "trello.open", &json!({"id": "c1"})).is_err(), "foreign host");
        assert!(h.handle(&c, &on, "trello.open", &json!({"id": "zzz"})).is_err());
        assert!(h.handle(&c, &widget("trello", json!({})), "trello.open", &json!({"id": "c2"})).is_err());
        assert_eq!(*opened.lock().unwrap(), ["https://trello.com/c/c2"]);
    }
}
