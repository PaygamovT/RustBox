//! Persistence in the agent data directory (`docs/PROTOCOL.md` section 5).
//!
//! * `config.json`: the phone panel [`Config`].
//! * `agent.json`: SHA-256 hashes of issued phone keys (never the keys).
//! * `cert.pem` / `key.pem`: the LAN certificate, see [`crate::tls`].

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rustbox_protocol::Config;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

const CONFIG_FILE: &str = "config.json";
const AGENT_FILE: &str = "agent.json";

/// Keys minted by `GET /api/pair` (USB) are kept to this many; the oldest is dropped.
pub const MAX_USB_KEYS: usize = 8;

/// Default data directory: `%APPDATA%\RustBox`, `~/.config/rustbox`,
/// `~/Library/Application Support/RustBox`.
pub fn default_data_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    if cfg!(any(windows, target_os = "macos")) {
        base.join("RustBox")
    } else {
        base.join("rustbox")
    }
}

/// SHA-256 of a key string as lowercase hex.
pub fn hash_key(key: &str) -> String {
    hex::encode(Sha256::digest(key.as_bytes()))
}

/// A fresh random 32-byte key as 64 hex characters.
pub fn generate_key() -> String {
    let mut b = [0u8; 32];
    rand::fill(&mut b[..]);
    hex::encode(b)
}

/// One issued phone key (hash only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyRecord {
    /// SHA-256 hex of the key.
    pub hash: String,
    /// Device label (`usb` for keys minted over the USB tunnel).
    pub device: String,
    /// Unix ms when issued.
    pub created: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct AgentFile {
    keys: Vec<KeyRecord>,
}

/// Config and key persistence. Thread-safe.
pub struct Store {
    dir: PathBuf,
    agent: Mutex<AgentFile>,
}

impl Store {
    /// Open (creating the directory if needed) and load `agent.json`.
    pub fn open(dir: impl Into<PathBuf>) -> io::Result<Store> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        let agent = match std::fs::read(dir.join(AGENT_FILE)) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => AgentFile::default(),
            Err(e) => return Err(e),
        };
        Ok(Store {
            dir,
            agent: Mutex::new(agent),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Load `config.json`, or the default config if missing or invalid.
    pub fn load_config(&self) -> Config {
        let cfg: Option<Config> = std::fs::read(self.dir.join(CONFIG_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        match cfg {
            Some(c) if c.validate().is_ok() => c,
            _ => Config::default(),
        }
    }

    pub fn save_config(&self, cfg: &Config) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(cfg).map_err(io::Error::other)?;
        write_atomic(&self.dir.join(CONFIG_FILE), &json)
    }

    /// Store the hash of `key`. `usb` keys are capped at [`MAX_USB_KEYS`].
    pub fn add_key(&self, key: &str, device: &str, now_ms: u64) -> io::Result<()> {
        let mut a = self.agent.lock().unwrap();
        a.keys.push(KeyRecord {
            hash: hash_key(key),
            device: device.to_string(),
            created: now_ms,
        });
        let usb: Vec<usize> = a
            .keys
            .iter()
            .enumerate()
            .filter(|(_, k)| k.device == "usb")
            .map(|(i, _)| i)
            .collect();
        if usb.len() > MAX_USB_KEYS {
            for i in usb[..usb.len() - MAX_USB_KEYS].iter().rev() {
                a.keys.remove(*i);
            }
        }
        let json = serde_json::to_vec_pretty(&*a).map_err(io::Error::other)?;
        write_atomic(&self.dir.join(AGENT_FILE), &json)
    }

    /// Constant-time check of a presented key against all stored hashes.
    /// Every stored hash is compared (no early exit).
    pub fn verify_key(&self, key: &str) -> bool {
        let presented = hash_key(key);
        let a = self.agent.lock().unwrap();
        let mut ok = 0u8;
        for k in &a.keys {
            if k.hash.len() == presented.len() {
                ok |= k.hash.as_bytes().ct_eq(presented.as_bytes()).unwrap_u8();
            }
        }
        ok == 1
    }

    pub fn key_count(&self) -> usize {
        self.agent.lock().unwrap().keys.len()
    }
}

/// Write via a temp file and rename so readers never see a partial file.
pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_config_persist() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(d.path()).unwrap();
        let k = generate_key();
        assert_eq!(k.len(), 64);
        assert!(!s.verify_key(&k));
        s.add_key(&k, "Pixel", 1).unwrap();
        assert!(s.verify_key(&k));
        assert!(!s.verify_key("nope"));
        let raw = std::fs::read_to_string(d.path().join("agent.json")).unwrap();
        assert!(!raw.contains(&k), "plain key must not be stored");

        let s2 = Store::open(d.path()).unwrap();
        assert!(s2.verify_key(&k));

        let mut c = s2.load_config();
        assert_eq!(c, Config::default());
        c.config_rev = 9;
        s2.save_config(&c).unwrap();
        assert_eq!(s2.load_config().config_rev, 9);
    }

    #[test]
    fn usb_keys_are_capped() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(d.path()).unwrap();
        let keep = generate_key();
        s.add_key(&keep, "Pixel", 0).unwrap();
        let mut first = String::new();
        for i in 0..MAX_USB_KEYS + 3 {
            let k = generate_key();
            if i == 0 {
                first = k.clone();
            }
            s.add_key(&k, "usb", i as u64).unwrap();
        }
        assert_eq!(s.key_count(), MAX_USB_KEYS + 1);
        assert!(!s.verify_key(&first));
        assert!(s.verify_key(&keep));
    }
}
