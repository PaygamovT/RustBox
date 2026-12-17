//! Locating the adb executable.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "adb.exe"
    } else {
        "adb"
    }
}

/// Finds adb: configured path, then PATH, then well-known SDK locations.
pub fn find_adb(configured: Option<&Path>) -> Option<PathBuf> {
    find_adb_with(configured, &|k| std::env::var_os(k))
}

/// Same as [`find_adb`] with an injectable environment lookup.
pub fn find_adb_with(
    configured: Option<&Path>,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    if let Some(p) = configured {
        if p.is_file() {
            return Some(p.to_path_buf());
        }
        if p.is_dir() {
            let c = p.join(exe_name());
            if c.is_file() {
                return Some(c);
            }
        }
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(path) = env("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(v) = env(var) {
            dirs.push(PathBuf::from(v).join("platform-tools"));
        }
    }
    if let Some(v) = env("LOCALAPPDATA") {
        dirs.push(
            PathBuf::from(v)
                .join("Android")
                .join("Sdk")
                .join("platform-tools"),
        );
    }
    if let Some(v) = env("HOME") {
        let home = PathBuf::from(v);
        dirs.push(home.join("Android").join("Sdk").join("platform-tools"));
        dirs.push(
            home.join("Library")
                .join("Android")
                .join("sdk")
                .join("platform-tools"),
        );
    }
    dirs.into_iter()
        .map(|d| d.join(exe_name()))
        .find(|c| c.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rustbox-adb-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn touch_adb(dir: &Path) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        let p = dir.join(exe_name());
        fs::write(&p, b"").unwrap();
        p
    }

    #[test]
    fn configured_wins() {
        let d = tmp("cfg");
        let adb = touch_adb(&d.join("a"));
        let other = touch_adb(&d.join("b"));
        let env =
            move |k: &str| (k == "PATH").then(|| other.parent().unwrap().as_os_str().to_owned());
        assert_eq!(find_adb_with(Some(&adb), &env), Some(adb));
    }

    #[test]
    fn configured_directory_and_fallback_to_path() {
        let d = tmp("dir");
        let adb = touch_adb(&d.join("a"));
        assert_eq!(
            find_adb_with(Some(&d.join("a")), &|_| None),
            Some(adb.clone())
        );
        let env = |k: &str| (k == "PATH").then(|| d.join("a").into_os_string());
        assert_eq!(find_adb_with(Some(&d.join("missing")), &env), Some(adb));
    }

    #[test]
    fn android_home_and_localappdata() {
        let d = tmp("sdk");
        let adb = touch_adb(&d.join("sdk").join("platform-tools"));
        let sdk = d.join("sdk").into_os_string();
        let env = |k: &str| (k == "ANDROID_HOME").then(|| sdk.clone());
        assert_eq!(find_adb_with(None, &env), Some(adb));

        let d2 = tmp("lad");
        let adb2 = touch_adb(&d2.join("Android").join("Sdk").join("platform-tools"));
        let lad = d2.into_os_string();
        let env2 = |k: &str| (k == "LOCALAPPDATA").then(|| lad.clone());
        assert_eq!(find_adb_with(None, &env2), Some(adb2));
    }

    #[test]
    fn nothing_found() {
        assert_eq!(find_adb_with(None, &|_| None), None);
    }
}
