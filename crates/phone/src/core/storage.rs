//! Persistent credentials (pairing data) behind a tiny trait.

use std::io;
use std::path::PathBuf;
use std::sync::Mutex;

use rustbox_protocol::PairData;

/// Where the phone keeps its pairing data. Implementations must be cheap to call.
pub trait Storage: Send + Sync {
    /// Stored pairing data, if any (corrupt data counts as none).
    fn load(&self) -> Option<PairData>;
    /// Replace the stored pairing data.
    fn save(&self, data: &PairData) -> io::Result<()>;
    /// Forget the stored pairing data.
    fn clear(&self) -> io::Result<()>;
}

/// In-memory storage, used by tests and by the `--key` dev mode.
#[derive(Debug, Default)]
pub struct MemStorage {
    inner: Mutex<Option<PairData>>,
}

impl MemStorage {
    pub fn new(initial: Option<PairData>) -> Self {
        MemStorage {
            inner: Mutex::new(initial),
        }
    }
}

impl Storage for MemStorage {
    fn load(&self) -> Option<PairData> {
        self.inner.lock().unwrap().clone()
    }
    fn save(&self, data: &PairData) -> io::Result<()> {
        *self.inner.lock().unwrap() = Some(data.clone());
        Ok(())
    }
    fn clear(&self) -> io::Result<()> {
        *self.inner.lock().unwrap() = None;
        Ok(())
    }
}

/// `pairing.json` inside the app files directory.
#[derive(Debug, Clone)]
pub struct FileStorage {
    path: PathBuf,
}

impl FileStorage {
    pub const FILE_NAME: &'static str = "pairing.json";

    /// `dir` is created on first save.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        FileStorage {
            path: dir.into().join(Self::FILE_NAME),
        }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Storage for FileStorage {
    fn load(&self) -> Option<PairData> {
        let text = std::fs::read_to_string(&self.path).ok()?;
        let data: PairData = serde_json::from_str(&text).ok()?;
        (!data.key.is_empty()).then_some(data)
    }

    fn save(&self, data: &PairData) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(data).map_err(io::Error::other)?;
        // Write-then-rename so a crash never leaves half a file.
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, &self.path)
    }

    fn clear(&self) -> io::Result<()> {
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PairData {
        PairData {
            pc: "PC".into(),
            hosts: vec!["10.0.0.2".into()],
            port: 8766,
            fingerprint: "ab".into(),
            key: "k".repeat(64),
        }
    }

    #[test]
    fn mem_round_trip() {
        let s = MemStorage::default();
        assert!(s.load().is_none());
        s.save(&sample()).unwrap();
        assert_eq!(s.load(), Some(sample()));
        s.clear().unwrap();
        assert!(s.load().is_none());
    }

    #[test]
    fn file_round_trip_and_corruption() {
        let dir = std::env::temp_dir().join(format!("rustbox-phone-test-{}", std::process::id()));
        let s = FileStorage::new(dir.join("nested"));
        assert!(s.load().is_none());
        s.save(&sample()).unwrap();
        assert_eq!(s.load(), Some(sample()));
        std::fs::write(s.path(), "{ not json").unwrap();
        assert!(s.load().is_none());
        s.save(&sample()).unwrap();
        s.clear().unwrap();
        s.clear().unwrap();
        assert!(s.load().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
