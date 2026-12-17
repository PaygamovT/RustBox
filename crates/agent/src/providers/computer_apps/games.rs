//! `games`: the game in front, from a collector that writes `<data_dir>/games-live.json`.
//!
//! The original widget only draws what an external collector pushes; this one reads a file the
//! collector (a PresentMon / CapFrameX wrapper, a script...) rewrites about once a second:
//! `{"game": "Portal 2", "fps": 144.2, "frame_ms": 6.9, "low1": 98, "low01": 71,
//!   "hw": {"gpu": "...", "gpu_util": 71, "cpu": "...", "cpu_util": 22, "ram": "13.2/31.9 GB"}}`.
//! A file older than 10 s means no game is active. The agent keeps the last 2 minutes of `fps`.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use anyhow::Result;
use serde_json::{json, Map, Value};

use crate::platform::{Provider, ProviderCtx};

const MAX_BYTES: u64 = 64 * 1024;
const STALE: Duration = Duration::from_secs(10);
const HIST: usize = 120;

#[derive(Default)]
pub struct GamesFeed {
    hist: Mutex<(String, VecDeque<f64>)>,
}

/// Keep only numbers and short strings of the collector's `hw` object.
fn clean_hw(v: &Value) -> Value {
    let mut out = Map::new();
    for (k, v) in v.as_object().into_iter().flatten().take(16) {
        match v {
            Value::Number(_) => {
                out.insert(k.clone(), v.clone());
            }
            Value::String(s) => {
                out.insert(k.clone(), json!(s.chars().take(60).collect::<String>()));
            }
            _ => {}
        }
    }
    Value::Object(out)
}

fn read(path: &Path) -> Option<Value> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_BYTES || SystemTime::now().duration_since(meta.modified().ok()?).ok()? > STALE {
        return None;
    }
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

impl GamesFeed {
    pub fn sample_file(&self, path: &Path) -> Value {
        let Some(doc) = read(path) else {
            return json!({ "supported": true, "active": false });
        };
        let game: String = doc["game"].as_str().unwrap_or("").chars().take(80).collect();
        if game.is_empty() {
            return json!({ "supported": true, "active": false });
        }
        let num = |k: &str| doc[k].as_f64().filter(|v| v.is_finite()).map(|v| (v * 10.0).round() / 10.0);
        let fps = num("fps");
        let mut h = self.hist.lock().unwrap();
        if h.0 != game {
            *h = (game.clone(), VecDeque::new());
        }
        if let Some(f) = fps {
            h.1.push_back(f);
            while h.1.len() > HIST {
                h.1.pop_front();
            }
        }
        json!({ "supported": true, "active": true, "game": game, "fps": fps, "frame_ms": num("frame_ms"),
                "low1": num("low1"), "low01": num("low01"), "hw": clean_hw(&doc["hw"]), "hist": h.1 })
    }
}

impl Provider for GamesFeed {
    fn name(&self) -> &'static str {
        "games"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, ctx: &ProviderCtx, _param: Option<&str>) -> Result<Value> {
        Ok(self.sample_file(&ctx.data_dir.join("games-live.json")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_collector_file_and_keeps_history() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("games-live.json");
        let f = GamesFeed::default();
        assert_eq!(f.sample_file(&p)["active"], false);
        std::fs::write(&p, r#"{"game":"Portal 2","fps":143.26,"frame_ms":6.9,"low1":98,"hw":{"gpu":"RX","gpu_util":71,"bad":[1],"x":null}}"#).unwrap();
        let v = f.sample_file(&p);
        assert_eq!(v["active"], true);
        assert_eq!(v["fps"], 143.3);
        assert_eq!(v["hw"]["gpu_util"], 71);
        assert!(v["hw"].get("bad").is_none());
        let v = f.sample_file(&p);
        assert_eq!(v["hist"].as_array().unwrap().len(), 2);
        std::fs::write(&p, r#"{"game":"Other","fps":60}"#).unwrap();
        assert_eq!(f.sample_file(&p)["hist"].as_array().unwrap().len(), 1, "history restarts per game");
    }

    #[test]
    fn bad_or_huge_files_mean_no_game() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("games-live.json");
        let f = GamesFeed::default();
        std::fs::write(&p, "{not json").unwrap();
        assert_eq!(f.sample_file(&p)["active"], false);
        std::fs::write(&p, vec![b' '; 70_000]).unwrap();
        assert_eq!(f.sample_file(&p)["active"], false);
    }
}
