//! `inbox`: the latest messages sent to `POST /api/notify` (title, text, level), kept in
//! `<data_dir>/inbox.json` (newest first, at most 50). Action `inbox.clear`.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Result;
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};

pub const MAX_ITEMS: usize = 50;
static LOCK: Mutex<()> = Mutex::new(());

fn file(dir: &Path) -> std::path::PathBuf {
    dir.join("inbox.json")
}

pub fn load(dir: &Path) -> Vec<Value> {
    std::fs::read(file(dir))
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).ok())
        .unwrap_or_default()
}

fn save(dir: &Path, items: &[Value]) -> std::io::Result<()> {
    let tmp = file(dir).with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(items)?)?;
    std::fs::rename(&tmp, file(dir))
}

fn clean(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect::<String>().trim().to_string()
}

/// Add a message. Returns `Err` for an empty message. `level`: `info` (default), `warn`, `error`.
pub fn push(dir: &Path, title: &str, text: &str, level: &str, now_ms: i64) -> Result<()> {
    let (title, text) = (clean(title, 80), clean(text, 400));
    if title.is_empty() && text.is_empty() {
        anyhow::bail!("an empty message");
    }
    let level = if matches!(level, "warn" | "error") { level } else { "info" };
    let _g = LOCK.lock().unwrap();
    let mut items = load(dir);
    items.insert(0, json!({ "title": title, "text": text, "level": level, "t": now_ms }));
    items.truncate(MAX_ITEMS);
    save(dir, &items)?;
    Ok(())
}

struct Feed;

impl Provider for Feed {
    fn name(&self) -> &'static str {
        "inbox"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(2)
    }
    fn sample(&self, ctx: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        let items = load(&ctx.data_dir);
        Ok(json!({ "count": items.len(), "items": items }))
    }
}

struct Clear;

impl ActionHandler for Clear {
    fn actions(&self) -> &'static [&'static str] {
        &["inbox.clear"]
    }
    fn handle(&self, ctx: &ProviderCtx, _: &Widget, _: &str, _: &Value) -> Result<Value> {
        let _g = LOCK.lock().unwrap();
        save(&ctx.data_dir, &[])?;
        Ok(Value::Null)
    }
}

pub fn register(reg: &mut Registry) {
    reg.register_provider(Box::new(Feed));
    reg.register_action_handler(Box::new(Clear));
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;
    use crate::platform::MemSecretStore;
    use std::sync::Arc;

    #[test]
    fn push_feed_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        push(dir.path(), "Build", "passed", "info", 1).unwrap();
        push(dir.path(), "Disk\u{7}", "almost full", "error", 2).unwrap();
        push(dir.path(), "x", "y", "bogus", 3).unwrap();
        assert!(push(dir.path(), " ", "", "info", 4).is_err());
        let c = ctx(dir.path(), Arc::new(MemSecretStore::new()));
        let v = Feed.sample(&c, None).unwrap();
        assert_eq!(v["count"], 3);
        assert_eq!((v["items"][0]["title"].as_str(), v["items"][0]["level"].as_str()), (Some("x"), Some("info")));
        assert_eq!(v["items"][1]["title"], "Disk");
        Clear.handle(&c, &widget("inbox", json!({})), "inbox.clear", &Value::Null).unwrap();
        assert_eq!(Feed.sample(&c, None).unwrap()["count"], 0);
    }

    #[test]
    fn the_list_is_capped() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..60 {
            push(dir.path(), &format!("m{i}"), "", "info", i).unwrap();
        }
        let l = load(dir.path());
        assert_eq!((l.len(), l[0]["title"].as_str()), (MAX_ITEMS, Some("m59")));
    }
}
