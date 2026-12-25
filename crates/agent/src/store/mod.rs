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
    /// Device label (`usb` for keys minted over the USB tunnel, until the phone reports its name).
    pub device: String,
    /// Unix ms when issued.
    pub created: u64,
    /// `usb` or `wifi`: how the key was minted (older files: derived from the label).
    #[serde(default)]
    pub via: String,
    /// Unix ms of the last authorised request (0 = never).
    #[serde(default)]
    pub last_seen: u64,
    /// The user renamed the phone in the editor: the phone's own name no longer replaces it.
    #[serde(default)]
    pub renamed: bool,
}

/// What the editor lists for one paired phone. Never contains the key or its hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PhoneInfo {
    /// First 12 hex characters of the key hash.
    pub id: String,
    pub name: String,
    pub via: String,
    pub created: u64,
    pub last_seen: u64,
    /// The phone has an event stream open right now.
    pub online: bool,
    /// Page the phone showed last (empty = unknown).
    pub page: String,
    /// SHA-256 of the program the phone runs (empty = unknown).
    pub app: String,
    /// Width and height of its screen in the panel's units (0 = unknown) and the language it
    /// shows: the editor previews the panel like this.
    pub screen: (u32, u32),
    pub lang: String,
}

/// Longest accepted phone name (characters).
pub const MAX_PHONE_NAME: usize = 40;

#[derive(Debug, Default)]
struct Live {
    streams: usize,
    page: String,
    app: String,
    screen: (u32, u32),
    lang: String,
    last_seen: u64,
    dirty: bool,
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
    live: Mutex<std::collections::HashMap<String, Live>>,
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
        let mut agent = agent;
        for k in &mut agent.keys {
            if k.via.is_empty() {
                k.via = if k.device == "usb" { "usb" } else { "wifi" }.into();
            }
        }
        Ok(Store {
            dir,
            agent: Mutex::new(agent),
            live: Mutex::new(Default::default()),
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
            via: if device == "usb" { "usb" } else { "wifi" }.into(),
            last_seen: now_ms,
            renamed: false,
        });
        let usb: Vec<usize> = a
            .keys
            .iter()
            .enumerate()
            .filter(|(_, k)| k.via == "usb")
            .map(|(i, _)| i)
            .collect();
        if usb.len() > MAX_USB_KEYS {
            for i in usb[..usb.len() - MAX_USB_KEYS].iter().rev() {
                a.keys.remove(*i);
            }
        }
        self.write_agent(&a)
    }

    fn write_agent(&self, a: &AgentFile) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(a).map_err(io::Error::other)?;
        write_atomic(&self.dir.join(AGENT_FILE), &json)
    }

    /// Hash of the stored key equal to `key`, if any (every hash is compared).
    fn find_hash(&self, key: &str) -> Option<String> {
        let presented = hash_key(key);
        let a = self.agent.lock().unwrap();
        let mut found = None;
        for k in &a.keys {
            if k.hash.len() == presented.len()
                && bool::from(k.hash.as_bytes().ct_eq(presented.as_bytes()))
            {
                found = Some(k.hash.clone());
            }
        }
        found
    }

    /// Verify like [`Store::verify_key`] and note the phone as seen now. The file is rewritten at
    /// most once a minute for this.
    pub fn verify_and_touch(&self, key: &str, now_ms: u64) -> bool {
        let Some(h) = self.find_hash(key) else {
            return false;
        };
        let flush = {
            let mut l = self.live.lock().unwrap();
            let e = l.entry(h).or_default();
            let flush = now_ms.saturating_sub(e.last_seen) >= 60_000;
            e.last_seen = now_ms;
            e.dirty = true;
            flush
        };
        if flush {
            let _ = self.flush_seen();
        }
        true
    }

    /// Copy the in-memory last-seen times into the file.
    pub fn flush_seen(&self) -> io::Result<()> {
        let mut a = self.agent.lock().unwrap();
        let mut l = self.live.lock().unwrap();
        for k in &mut a.keys {
            if let Some(e) = l.get_mut(&k.hash) {
                if e.dirty {
                    k.last_seen = k.last_seen.max(e.last_seen);
                    e.dirty = false;
                }
            }
        }
        drop(l);
        self.write_agent(&a)
    }

    /// An event stream of the phone owning `key` opened (`true`) or closed (`false`).
    pub fn stream_event(&self, hash: &str, open: bool) {
        let mut l = self.live.lock().unwrap();
        let e = l.entry(hash.to_string()).or_default();
        if open {
            e.streams += 1;
        } else {
            e.streams = e.streams.saturating_sub(1);
        }
    }

    /// Hash of `key` when it is a stored key (used to tie a stream to its phone).
    pub fn hash_of_valid_key(&self, key: &str) -> Option<String> {
        self.find_hash(key)
    }

    /// What the phone itself reports: its name (unless renamed) and its current page.
    pub fn report(&self, key: &str, name: Option<&str>, page: Option<&str>) -> io::Result<()> {
        let Some(h) = self.find_hash(key) else {
            return Ok(());
        };
        if let Some(p) = page {
            let mut l = self.live.lock().unwrap();
            l.entry(h.clone()).or_default().page = p.chars().take(64).collect();
        }
        let name = name.map(clean_name).filter(|n| !n.is_empty());
        if let Some(n) = name {
            let mut a = self.agent.lock().unwrap();
            if let Some(k) = a.keys.iter_mut().find(|k| k.hash == h) {
                if !k.renamed && k.device != n {
                    k.device = n;
                    return self.write_agent(&a);
                }
            }
        }
        Ok(())
    }

    /// The program version (SHA-256) a phone says it runs.
    pub fn report_app(&self, key: &str, app: &str) {
        if let Some(h) = self.find_hash(key) {
            let mut l = self.live.lock().unwrap();
            l.entry(h).or_default().app = app.chars().take(64).collect();
        }
    }

    /// Size of a phone's screen and its language.
    pub fn report_look(&self, key: &str, screen: (u32, u32), lang: &str) {
        let sane = |n: u32| (100..=10_000).contains(&n);
        if !sane(screen.0) || !sane(screen.1) {
            return;
        }
        if let Some(h) = self.find_hash(key) {
            let mut l = self.live.lock().unwrap();
            let e = l.entry(h).or_default();
            e.screen = screen;
            e.lang = lang
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .take(8)
                .collect();
        }
    }

    /// Paired phones, newest first.
    pub fn phones(&self) -> Vec<PhoneInfo> {
        let a = self.agent.lock().unwrap();
        let l = self.live.lock().unwrap();
        let mut v: Vec<PhoneInfo> = a
            .keys
            .iter()
            .map(|k| {
                let e = l.get(&k.hash);
                PhoneInfo {
                    id: k.hash[..12.min(k.hash.len())].to_string(),
                    name: k.device.clone(),
                    via: k.via.clone(),
                    created: k.created,
                    last_seen: e.map_or(0, |e| e.last_seen).max(k.last_seen),
                    online: e.is_some_and(|e| e.streams > 0),
                    page: e.map(|e| e.page.clone()).unwrap_or_default(),
                    app: e.map(|e| e.app.clone()).unwrap_or_default(),
                    screen: e.map(|e| e.screen).unwrap_or_default(),
                    lang: e.map(|e| e.lang.clone()).unwrap_or_default(),
                }
            })
            .collect();
        v.sort_by(|x, y| {
            y.last_seen
                .cmp(&x.last_seen)
                .then(y.created.cmp(&x.created))
        });
        v
    }

    /// Rename a phone (the editor's name sticks). `Ok(false)` = no such phone.
    pub fn rename_phone(&self, id: &str, name: &str) -> io::Result<bool> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty name"));
        }
        let mut a = self.agent.lock().unwrap();
        match a
            .keys
            .iter_mut()
            .find(|k| k.hash.starts_with(id) && id.len() >= 6)
        {
            Some(k) => {
                k.device = name;
                k.renamed = true;
                self.write_agent(&a)?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Revoke a phone: its key stops working at once. `Ok(false)` = no such phone.
    pub fn revoke_phone(&self, id: &str) -> io::Result<bool> {
        let mut a = self.agent.lock().unwrap();
        let Some(i) = a
            .keys
            .iter()
            .position(|k| k.hash.starts_with(id) && id.len() >= 6)
        else {
            return Ok(false);
        };
        let hash = a.keys.remove(i).hash;
        self.live.lock().unwrap().remove(&hash);
        self.write_agent(&a)?;
        Ok(true)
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

/// A phone name: control characters dropped, trimmed, at most [`MAX_PHONE_NAME`] characters.
pub fn clean_name(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_PHONE_NAME)
        .collect()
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
    fn phones_are_listed_renamed_and_revoked() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(d.path()).unwrap();
        let (a, b) = (generate_key(), generate_key());
        s.add_key(&a, "usb", 10).unwrap();
        s.add_key(&b, "Pixel", 20).unwrap();
        // the phone reports its name: the usb label is replaced
        s.report(&a, Some("  Flip 3\n"), Some("home")).unwrap();
        let list = s.phones();
        assert_eq!(list.len(), 2);
        let flip = list.iter().find(|p| p.name == "Flip 3").unwrap();
        assert_eq!(
            (flip.via.as_str(), flip.page.as_str(), flip.online),
            ("usb", "home", false)
        );
        // seen + stream presence
        assert!(s.verify_and_touch(&a, 5_000_000));
        assert!(!s.verify_and_touch("nope", 5_000_000));
        let h = s.hash_of_valid_key(&a).unwrap();
        s.stream_event(&h, true);
        let flip = s.phones().into_iter().find(|p| p.name == "Flip 3").unwrap();
        assert!(flip.online && flip.last_seen == 5_000_000);
        s.stream_event(&h, false);
        assert!(!s.phones().iter().any(|p| p.online));
        // a user rename sticks against later reports
        assert!(s.rename_phone(&flip.id, "Desk panel").unwrap());
        s.report(&a, Some("Flip 3"), None).unwrap();
        assert!(s.phones().iter().any(|p| p.name == "Desk panel"));
        assert!(s.rename_phone(&flip.id, "   ").is_err());
        assert!(!s.rename_phone("zzzzzzzz", "x").unwrap());
        // persisted, and the plain key is still never stored
        s.flush_seen().unwrap();
        let s2 = Store::open(d.path()).unwrap();
        assert!(s2
            .phones()
            .iter()
            .any(|p| p.name == "Desk panel" && p.last_seen == 5_000_000));
        // revoke: the key stops working
        assert!(s2.revoke_phone(&flip.id).unwrap());
        assert!(!s2.verify_key(&a) && s2.verify_key(&b));
        assert!(!s2.revoke_phone(&flip.id).unwrap());
        assert!(!s2.revoke_phone("ab").unwrap(), "short ids never match");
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
