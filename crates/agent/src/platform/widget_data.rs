//! Per-widget user data (`docs/PROTOCOL.md` section 10).

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;

use rustbox_protocol::{Config, WidgetDataEvent};
use serde_json::{json, Value};

use crate::store::write_atomic;

/// Largest accepted `PUT` body.
pub const MAX_WIDGET_DATA_BYTES: usize = 64 * 1024;

#[derive(Debug)]
pub enum WidgetDataError {
    TooLarge,
    Io(io::Error),
}

impl fmt::Display for WidgetDataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WidgetDataError::TooLarge => {
                write!(f, "widget data exceeds {MAX_WIDGET_DATA_BYTES} bytes")
            }
            WidgetDataError::Io(e) => write!(f, "cannot save widget data: {e}"),
        }
    }
}

/// File-backed JSON documents under `<data_dir>/widget-data/<page>__<widget>.json`.
pub struct WidgetDataStore {
    dir: PathBuf,
    revs: Mutex<HashMap<String, u64>>,
}

/// Encode an id as a file-name component: `[A-Za-z0-9-.]` and `_` stay, everything else becomes
/// `%XX`; an id that is `.`/`..`, starts with `.`, or contains `__` is escaped further so a
/// component can never be a path traversal or collide with the `__` separator.
fn component(id: &str) -> String {
    let mut out = String::new();
    let has_sep = id.contains("__");
    for (i, c) in id.chars().enumerate() {
        let plain =
            c.is_ascii_alphanumeric() || c == '-' || (c == '_' && !has_sep) || (c == '.' && i > 0);
        if plain {
            out.push(c);
        } else {
            let mut b = [0u8; 4];
            for byte in c.encode_utf8(&mut b).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    if out.is_empty() {
        out.push_str("%00");
    }
    out.chars().take(200).collect()
}

fn file_stem(page: &str, widget: &str) -> String {
    format!("{}__{}", component(page), component(widget))
}

impl WidgetDataStore {
    pub fn open(data_dir: impl Into<PathBuf>) -> io::Result<WidgetDataStore> {
        let dir = data_dir.into().join("widget-data");
        std::fs::create_dir_all(&dir)?;
        Ok(WidgetDataStore {
            dir,
            revs: Mutex::new(HashMap::new()),
        })
    }

    fn path(&self, page: &str, widget: &str) -> PathBuf {
        self.dir.join(format!("{}.json", file_stem(page, widget)))
    }

    /// Stored document, `{}` if none.
    pub fn get(&self, page: &str, widget: &str) -> Value {
        std::fs::read(self.path(page, widget))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_else(|| json!({}))
    }

    pub fn rev(&self, page: &str, widget: &str) -> u64 {
        self.revs
            .lock()
            .unwrap()
            .get(&file_stem(page, widget))
            .copied()
            .unwrap_or(0)
    }

    /// Persist `data` (compact JSON <= 64 KiB) and return the event to broadcast.
    pub fn put(
        &self,
        page: &str,
        widget: &str,
        data: Value,
    ) -> Result<WidgetDataEvent, WidgetDataError> {
        let bytes =
            serde_json::to_vec(&data).map_err(|e| WidgetDataError::Io(io::Error::other(e)))?;
        if bytes.len() > MAX_WIDGET_DATA_BYTES {
            return Err(WidgetDataError::TooLarge);
        }
        write_atomic(&self.path(page, widget), &bytes).map_err(WidgetDataError::Io)?;
        let mut revs = self.revs.lock().unwrap();
        let rev = revs.entry(file_stem(page, widget)).or_insert(0);
        *rev += 1;
        Ok(WidgetDataEvent {
            page: page.into(),
            widget: widget.into(),
            rev: *rev,
            data,
        })
    }

    /// Delete the data of every widget that is no longer in `config`.
    pub fn retain_config(&self, config: &Config) {
        let keep: BTreeSet<String> = config
            .pages
            .iter()
            .flat_map(|p| p.widgets.iter().map(move |w| file_stem(&p.id, &w.id)))
            .collect();
        self.revs.lock().unwrap().retain(|k, _| keep.contains(k));
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Some(stem) = name.strip_suffix(".json") {
                if !keep.contains(stem) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustbox_protocol::{Page, Widget};

    fn store() -> (tempfile::TempDir, WidgetDataStore) {
        let d = tempfile::tempdir().unwrap();
        let s = WidgetDataStore::open(d.path()).unwrap();
        (d, s)
    }

    #[test]
    fn default_put_get_rev() {
        let (_d, s) = store();
        assert_eq!(s.get("home", "w1"), json!({}));
        assert_eq!(s.rev("home", "w1"), 0);
        let e = s.put("home", "w1", json!({"a": [1, 2]})).unwrap();
        assert_eq!(
            (e.rev, e.page.as_str(), e.widget.as_str()),
            (1, "home", "w1")
        );
        assert_eq!(s.get("home", "w1"), json!({"a": [1, 2]}));
        assert_eq!(s.put("home", "w1", json!(1)).unwrap().rev, 2);
        assert_eq!(s.get("home", "w1"), json!(1));
    }

    #[test]
    fn size_limit() {
        let (_d, s) = store();
        let big = json!({"x": "a".repeat(MAX_WIDGET_DATA_BYTES)});
        assert!(matches!(
            s.put("p", "w", big),
            Err(WidgetDataError::TooLarge)
        ));
        assert_eq!(s.rev("p", "w"), 0);
        // exactly at the limit is fine: {"x":"..."} has 8 bytes of framing
        let ok = json!({"x": "a".repeat(MAX_WIDGET_DATA_BYTES - 8)});
        assert!(s.put("p", "w", ok).is_ok());
    }

    #[test]
    fn traversal_is_neutralised() {
        let (d, s) = store();
        for (p, w) in [
            ("../x", "w"),
            ("p", "../../evil"),
            ("..", ".."),
            ("a/b", "c\\d"),
            ("", ""),
        ] {
            s.put(p, w, json!({"k": 1})).unwrap();
            assert_eq!(s.get(p, w), json!({"k": 1}), "{p:?} {w:?}");
        }
        // Nothing escaped the widget-data dir.
        assert!(!d.path().join("x__w.json").exists());
        assert!(!d.path().join("evil.json").exists());
        let files: Vec<_> = std::fs::read_dir(d.path().join("widget-data"))
            .unwrap()
            .collect();
        assert_eq!(files.len(), 5);
        for f in files {
            let n = f.unwrap().file_name().to_string_lossy().to_string();
            assert!(
                !n.contains('/') && !n.contains('\\') && !n.starts_with('.'),
                "{n}"
            );
        }
    }

    #[test]
    fn separator_collisions_avoided() {
        assert_ne!(file_stem("a", "b__c"), file_stem("a__b", "c"));
        assert_eq!(file_stem("home", "w1"), "home__w1");
    }

    #[test]
    fn retain_removes_orphans() {
        let (d, s) = store();
        s.put("home", "w1", json!(1)).unwrap();
        s.put("home", "w2", json!(2)).unwrap();
        let w = |id: &str| Widget {
            id: id.into(),
            kind: "clock".into(),
            ..Widget::default()
        };
        let cfg = Config {
            pages: vec![Page {
                id: "home".into(),
                title: "H".into(),
                widgets: vec![w("w1")],
                ..Page::default()
            }],
            ..Config::default()
        };
        s.retain_config(&cfg);
        assert_eq!(s.get("home", "w1"), json!(1));
        assert_eq!(s.get("home", "w2"), json!({}));
        assert!(!d.path().join("widget-data/home__w2.json").exists());
        assert_eq!(s.rev("home", "w2"), 0);
    }
}
