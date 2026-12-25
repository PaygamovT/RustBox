//! Updating the app itself over the agent's connection. Nearly the whole app is one native library,
//! so a new version is just a file: it is downloaded, checked, kept in the app's private folder and
//! loaded at the next start by the small Java shell (`android/java/Engine.java`). Only a change of
//! that shell needs Android's installer.
//!
//! Files in the folder, shared with the shell:
//! `<sha256>.so` a library; `next` = the one to start; `tries` = starts since it last proved
//! itself; `bad` = versions that did not start; `updated` = tell the user after the restart.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use rustbox_protocol::PhoneApp;
use sha2::{Digest, Sha256};

/// The oldest shell this program runs in (`Engine.SHELL`). Widgets that need a newer one say so.
/// `android/build.ps1` reads this line.
pub const NEEDS_SHELL: u32 = 1;

/// The user asked for the whole package (see [`ask_for_package`]).
static PACKAGE_WANTED: AtomicBool = AtomicBool::new(false);

/// A widget needs a newer shell and the user agreed to install it.
pub fn ask_for_package() {
    PACKAGE_WANTED.store(true, Ordering::SeqCst);
}

/// `true` once after [`ask_for_package`].
pub fn package_wanted() -> bool {
    PACKAGE_WANTED.swap(false, Ordering::SeqCst)
}

/// Bigger announcements are a mistake.
pub const MAX_LIB: u64 = 64 * 1024 * 1024;
pub const MAX_APK: u64 = 96 * 1024 * 1024;

/// ABI of this build in Android's terms (empty = cannot be updated this way).
pub const ABI: &str = if cfg!(target_arch = "aarch64") {
    "arm64-v8a"
} else {
    ""
};

/// What an announcement asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Nothing,
    /// Fetch the library and restart.
    Library,
    /// The shell is too old: fetch the APK and ask Android to install it.
    Package,
}

/// A finished download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ready {
    Restart,
    Install(PathBuf),
}

#[derive(Debug)]
pub struct Engine {
    dir: PathBuf,
    /// SHA-256 of the running library.
    pub running: String,
    shell: u32,
    abi: String,
    /// One download at a time.
    pub busy: AtomicBool,
}

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn is_sha(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Engine {
    pub fn new(dir: PathBuf, running: String, shell: u32, abi: &str) -> Engine {
        Engine {
            dir,
            running,
            shell,
            abi: abi.into(),
            busy: AtomicBool::new(false),
        }
    }

    /// The updater of this process, when the shell that started it supports updates: it says so
    /// in environment variables.
    pub fn from_shell() -> Option<Engine> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let (dir, file) = (var("RUSTBOX_ENGINE_DIR")?, var("RUSTBOX_ENGINE_FILE")?);
        let shell = var("RUSTBOX_SHELL")?.parse().ok()?;
        let running = sha256(&std::fs::read(file).ok()?);
        Some(Engine::new(dir.into(), running, shell, ABI))
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join(name))
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    pub fn plan(&self, offer: &PhoneApp) -> Plan {
        if self.abi.is_empty() || offer.abi != self.abi || !is_sha(&offer.lib_sha256) {
            return Plan::Nothing;
        }
        if offer.shell > self.shell {
            let known =
                is_sha(&offer.apk_sha256) && offer.apk_size > 0 && offer.apk_size <= MAX_APK;
            // the user may have said no: ask once per package
            return if known && self.read("asked") != offer.apk_sha256 {
                Plan::Package
            } else {
                Plan::Nothing
            };
        }
        let same = offer.lib_sha256.eq_ignore_ascii_case(&self.running);
        let bad = self.read("bad").lines().any(|l| l == offer.lib_sha256);
        if offer.shell < self.shell
            || same
            || bad
            || offer.lib_size == 0
            || offer.lib_size > MAX_LIB
        {
            return Plan::Nothing;
        }
        Plan::Library
    }

    /// The package the user asked for, when it brings a newer shell.
    pub fn plan_package(&self, offer: &PhoneApp) -> Plan {
        let good = is_sha(&offer.apk_sha256) && offer.apk_size > 0 && offer.apk_size <= MAX_APK;
        if good && offer.abi == self.abi && offer.apk_shell.max(offer.shell) > self.shell {
            Plan::Package
        } else {
            Plan::Nothing
        }
    }

    /// Keep a downloaded library for the next start. Refuses anything but the announced file.
    pub fn store_library(&self, bytes: &[u8], sha: &str) -> io::Result<()> {
        if !is_sha(sha) || sha256(bytes) != sha {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the update arrived damaged",
            ));
        }
        let name = format!("{sha}.so");
        self.write(&name, bytes)?;
        let path = self.dir.join(&name);
        let mut p = std::fs::metadata(&path)?.permissions();
        // Android insists that loaded code is not writable
        p.set_readonly(true);
        std::fs::set_permissions(&path, p)?;
        let _ = std::fs::remove_file(self.dir.join("tries"));
        self.write("updated", b"1")?;
        self.write("next", sha.as_bytes())
    }

    pub fn store_package(&self, bytes: &[u8], sha: &str) -> io::Result<PathBuf> {
        if !is_sha(sha) || sha256(bytes) != sha {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the update arrived damaged",
            ));
        }
        self.write("update.apk", bytes)?;
        self.write("asked", sha.as_bytes())?;
        Ok(self.dir.join("update.apk"))
    }

    /// Whole file or nothing, also when the phone dies in the middle.
    fn write(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let (tmp, path) = (self.dir.join(format!("{name}.tmp")), self.dir.join(name));
        std::fs::write(&tmp, bytes)?;
        std::fs::File::options()
            .write(true)
            .open(&tmp)?
            .sync_all()?;
        remove(&path);
        std::fs::rename(&tmp, &path)
    }

    /// The running version works: stop counting its starts and drop older ones.
    /// `true` = this is the first start after an update.
    pub fn confirm(&self) -> bool {
        remove(&self.dir.join("tries"));
        let next = self.read("next");
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".so") && name != format!("{next}.so") || name.ends_with(".tmp") {
                remove(&e.path());
            }
        }
        let updated = self.dir.join("updated");
        let first = updated.exists() && next == self.running;
        if first {
            remove(&updated);
        }
        first
    }

    /// Take the download slot; `false` when one is running.
    pub fn start(&self) -> bool {
        !self.busy.swap(true, Ordering::SeqCst)
    }

    pub fn done(&self) {
        self.busy.store(false, Ordering::SeqCst);
    }
}

fn remove(path: &Path) {
    #[cfg(windows)] // read-only files cannot be deleted there (tests)
    if let Ok(m) = std::fs::metadata(path) {
        let mut p = m.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(false);
        let _ = std::fs::set_permissions(path, p);
    }
    let _ = std::fs::remove_file(path);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rustbox-engine-{}-{name}", std::process::id()));
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            remove(&e.path());
        }
        d
    }

    fn offer(lib: &[u8]) -> PhoneApp {
        PhoneApp {
            abi: "arm64-v8a".into(),
            shell: 1,
            apk_shell: 1,
            lib_sha256: sha256(lib),
            lib_size: lib.len() as u64,
            apk_sha256: sha256(b"apk"),
            apk_size: 3,
        }
    }

    #[test]
    fn plans() {
        let e = Engine::new(temp("plans"), sha256(b"old"), 1, "arm64-v8a");
        assert_eq!(e.plan(&offer(b"new")), Plan::Library);
        assert_eq!(e.plan(&offer(b"old")), Plan::Nothing, "already running");
        assert_eq!(
            e.plan(&PhoneApp {
                abi: "x86_64".into(),
                ..offer(b"new")
            }),
            Plan::Nothing
        );
        assert_eq!(
            e.plan(&PhoneApp {
                lib_size: MAX_LIB + 1,
                ..offer(b"new")
            }),
            Plan::Nothing
        );
        assert_eq!(
            e.plan(&PhoneApp {
                shell: 0,
                ..offer(b"new")
            }),
            Plan::Nothing,
            "older agent"
        );
        let shell2 = PhoneApp {
            shell: 2,
            ..offer(b"new")
        };
        assert_eq!(e.plan(&shell2), Plan::Package);
        e.store_package(b"apk", &sha256(b"apk")).unwrap();
        assert_eq!(e.plan(&shell2), Plan::Nothing, "asked once");
        assert_eq!(
            e.plan_package(&shell2),
            Plan::Package,
            "until the user wants it"
        );
        // a package with a newer shell than the program needs waits for the user
        let newer = PhoneApp {
            apk_shell: 2,
            ..offer(b"new")
        };
        assert_eq!(e.plan(&newer), Plan::Library);
        assert_eq!(e.plan_package(&newer), Plan::Package);
        assert_eq!(e.plan_package(&offer(b"new")), Plan::Nothing);
    }

    #[test]
    fn library_is_checked_kept_and_confirmed() {
        let dir = temp("store");
        let e = Engine::new(dir.clone(), sha256(b"one"), 1, "arm64-v8a");
        assert!(e.store_library(b"damaged", &sha256(b"two")).is_err());
        assert!(!dir.join("next").exists(), "nothing to start");
        e.store_library(b"one", &sha256(b"one")).unwrap();
        e.store_library(b"two", &sha256(b"two")).unwrap();
        assert_eq!(e.read("next"), sha256(b"two"));
        assert!(!e.confirm(), "still the old program");
        // after the restart
        let e = Engine::new(dir.clone(), sha256(b"two"), 1, "arm64-v8a");
        std::fs::write(dir.join("tries"), "1").unwrap();
        assert!(e.confirm(), "first start");
        assert!(!e.confirm());
        assert!(
            !dir.join("tries").exists() && !dir.join(format!("{}.so", sha256(b"one"))).exists()
        );
        assert!(dir.join(format!("{}.so", sha256(b"two"))).exists());
    }

    #[test]
    fn a_version_that_did_not_start_is_not_fetched_again() {
        let dir = temp("bad");
        let e = Engine::new(dir.clone(), sha256(b"old"), 1, "arm64-v8a");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("bad"), format!("{}\n", sha256(b"new"))).unwrap();
        assert_eq!(e.plan(&offer(b"new")), Plan::Nothing);
        assert_eq!(e.plan(&offer(b"newer")), Plan::Library);
    }
}
