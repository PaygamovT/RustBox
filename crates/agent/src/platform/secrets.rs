//! Secret storage (`docs/PROTOCOL.md` section 11). Values are never logged or put into errors.

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;

/// Name -> value store read by providers.
pub trait SecretStore: Send + Sync {
    fn get(&self, name: &str) -> Option<String>;
    /// Sorted secret names (never values).
    fn names(&self) -> Vec<String>;
    /// `None` deletes.
    fn set(&self, name: &str, value: Option<String>) -> io::Result<()>;
    /// Replace every stored value inside `text` with `***`.
    fn redact(&self, text: &str) -> String;
}

fn redact_values<'a>(text: &str, values: impl Iterator<Item = &'a String>) -> String {
    let mut out = text.to_string();
    // Longest first so a secret that contains another is fully hidden.
    let mut vs: Vec<&String> = values.filter(|v| !v.is_empty()).collect();
    vs.sort_by_key(|v| std::cmp::Reverse(v.len()));
    for v in vs {
        out = out.replace(v.as_str(), "***");
    }
    out
}

/// Valid secret name: 1-64 chars of `[A-Za-z0-9_.-]`.
pub fn valid_secret_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// In-memory store (tests and fallbacks).
#[derive(Default)]
pub struct MemSecretStore(Mutex<BTreeMap<String, String>>);

impl MemSecretStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl fmt::Debug for MemSecretStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemSecretStore")
            .field("names", &self.names())
            .finish()
    }
}

impl SecretStore for MemSecretStore {
    fn get(&self, name: &str) -> Option<String> {
        self.0.lock().unwrap().get(name).cloned()
    }
    fn names(&self) -> Vec<String> {
        self.0.lock().unwrap().keys().cloned().collect()
    }
    fn set(&self, name: &str, value: Option<String>) -> io::Result<()> {
        let mut m = self.0.lock().unwrap();
        match value {
            Some(v) => m.insert(name.into(), v),
            None => m.remove(name),
        };
        Ok(())
    }
    fn redact(&self, text: &str) -> String {
        redact_values(text, self.0.lock().unwrap().values())
    }
}

/// `<data_dir>/secrets.json`, a flat JSON object. Restricted to the owner (0600) on Unix; on
/// Windows the file inherits the permissions of the per-user data directory.
pub struct FileSecretStore {
    path: PathBuf,
    map: Mutex<BTreeMap<String, String>>,
}

impl fmt::Debug for FileSecretStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileSecretStore")
            .field("path", &self.path)
            .field("names", &self.names())
            .finish()
    }
}

impl FileSecretStore {
    /// Load `<dir>/secrets.json` (missing or corrupt = empty).
    pub fn open(dir: impl Into<PathBuf>) -> FileSecretStore {
        let path = dir.into().join("secrets.json");
        let map = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        FileSecretStore {
            path,
            map: Mutex::new(map),
        }
    }

    fn save(&self, map: &BTreeMap<String, String>) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(map).map_err(io::Error::other)?;
        let tmp = self.path.with_extension("tmp");
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600); // owner only, from the first byte
        }
        std::io::Write::write_all(&mut opts.open(&tmp)?, &json)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

impl SecretStore for FileSecretStore {
    fn get(&self, name: &str) -> Option<String> {
        self.map.lock().unwrap().get(name).cloned()
    }
    fn names(&self) -> Vec<String> {
        self.map.lock().unwrap().keys().cloned().collect()
    }
    fn set(&self, name: &str, value: Option<String>) -> io::Result<()> {
        let mut m = self.map.lock().unwrap();
        let mut next = m.clone();
        match value {
            Some(v) => next.insert(name.into(), v),
            None => next.remove(name),
        };
        self.save(&next)?;
        *m = next;
        Ok(())
    }
    fn redact(&self, text: &str) -> String {
        redact_values(text, self.map.lock().unwrap().values())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_delete() {
        let d = tempfile::tempdir().unwrap();
        let s = FileSecretStore::open(d.path());
        assert!(s.names().is_empty());
        s.set("b", Some("two".into())).unwrap();
        s.set("a", Some("one".into())).unwrap();
        assert_eq!(s.names(), ["a", "b"]);
        assert_eq!(s.get("a").as_deref(), Some("one"));
        let again = FileSecretStore::open(d.path());
        assert_eq!(again.get("b").as_deref(), Some("two"));
        again.set("a", None).unwrap();
        assert_eq!(FileSecretStore::open(d.path()).names(), ["b"]);
        assert!(again.get("a").is_none());
    }

    #[test]
    fn corrupt_file_is_empty() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("secrets.json"), b"not json").unwrap();
        assert!(FileSecretStore::open(d.path()).names().is_empty());
    }

    #[test]
    fn redaction_and_debug() {
        let d = tempfile::tempdir().unwrap();
        let s = FileSecretStore::open(d.path());
        s.set("tok", Some("hunter2-long".into())).unwrap();
        s.set("short", Some("hunter2".into())).unwrap();
        let r = s.redact("GET /x?key=hunter2-long failed, hunter2");
        assert_eq!(r, "GET /x?key=*** failed, ***");
        let dbg = format!("{s:?}");
        assert!(dbg.contains("tok") && !dbg.contains("hunter2"));
        let m = MemSecretStore::new();
        m.set("t", Some("sekrit".into())).unwrap();
        assert!(!format!("{m:?}").contains("sekrit"));
        assert!(!m.redact("a sekrit b").contains("sekrit"));
    }

    #[test]
    fn names() {
        assert!(valid_secret_name("slack_token"));
        assert!(!valid_secret_name(""));
        assert!(!valid_secret_name("a b"));
        assert!(!valid_secret_name(&"x".repeat(65)));
    }
}
