//! Installed applications (feed `sys-apps`) and launching one (`sys.open`).
//!
//! Sources: Windows Start-menu shortcuts, macOS `*.app` bundles, Linux `.desktop` entries. The phone
//! only sends the app id; the agent opens apps from its own scan, never from a path the phone sends.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    /// Shortcut / bundle / desktop file.
    pub path: PathBuf,
    /// Linux only: the `Exec` line.
    pub exec: Option<String>,
}

/// Stable short id: FNV-1a of the path, hex.
pub fn app_id(path: &Path) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in path.to_string_lossy().to_lowercase().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn skip_name(n: &str) -> bool {
    let l = n.to_lowercase();
    l.contains("uninstall") || l.starts_with("readme") || l.ends_with(" help") || l == "desktop.ini"
}

/// Walks `dir` (depth <= 3) for files with extension `ext`.
fn walk(dir: &Path, ext: &str, depth: u8, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() && !(ext == "app" && p.extension().is_some_and(|x| x == "app")) {
            if depth > 0 {
                walk(&p, ext, depth - 1, out);
            }
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case(ext)) {
            out.push(p);
        }
    }
}

/// Reads `Name=`, `Exec=` and the display flags of a `.desktop` file; `None` when it is hidden or not an app.
pub fn parse_desktop(text: &str) -> Option<(String, String)> {
    let (mut name, mut exec, mut hidden, mut app) = (None, None, false, true);
    let mut in_entry = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_entry = l == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(v) = l.strip_prefix("Name=") {
            name.get_or_insert(v.to_string());
        } else if let Some(v) = l.strip_prefix("Exec=") {
            exec.get_or_insert(v.to_string());
        } else if l == "NoDisplay=true" || l == "Hidden=true" {
            hidden = true;
        } else if let Some(v) = l.strip_prefix("Type=") {
            app = v == "Application";
        }
    }
    if hidden || !app {
        return None;
    }
    Some((name?, exec?))
}

/// Splits an `Exec=` line into argv, dropping the `%f`-style field codes.
pub fn exec_argv(exec: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut cur, mut quote, mut any) = (String::new(), false, false);
    for c in exec.chars() {
        match c {
            '"' => {
                quote = !quote;
                any = true;
            }
            ' ' if !quote => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out.retain(|a| !(a.len() == 2 && a.starts_with('%')));
    out
}

pub fn scan() -> Vec<App> {
    let mut apps = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |name: String, path: PathBuf, exec: Option<String>| {
        if name.is_empty() || skip_name(&name) || !seen.insert(name.to_lowercase()) {
            return;
        }
        apps.push(App {
            id: app_id(&path),
            name,
            path,
            exec,
        });
    };
    let mut files = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramData", "APPDATA"] {
            if let Ok(base) = std::env::var(var) {
                walk(&Path::new(&base).join(r"Microsoft\Windows\Start Menu\Programs"), "lnk", 3, &mut files);
            }
        }
        for p in files {
            let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            add(name, p, None);
        }
    } else if cfg!(target_os = "macos") {
        let home = std::env::var("HOME").unwrap_or_default();
        for d in ["/Applications", "/System/Applications", &format!("{home}/Applications")] {
            walk(Path::new(d), "app", 1, &mut files);
        }
        for p in files {
            let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            add(name, p, None);
        }
    } else {
        let home = std::env::var("HOME").unwrap_or_default();
        for d in ["/usr/share/applications", "/usr/local/share/applications", &format!("{home}/.local/share/applications")] {
            walk(Path::new(d), "desktop", 1, &mut files);
        }
        for p in files {
            if let Some((name, exec)) = std::fs::read_to_string(&p).ok().and_then(|t| parse_desktop(&t)) {
                add(name, p, Some(exec));
            }
        }
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

pub fn feed_json(apps: &[App]) -> Value {
    json!({
        "supported": true,
        "can_open": true,
        "apps": apps.iter().map(|a| json!({"id": a.id, "name": a.name})).collect::<Vec<_>>(),
    })
}

/// Launches `app` (detached).
pub fn launch(app: &App) -> Result<()> {
    use std::process::{Command, Stdio};
    let mut cmd;
    if cfg!(windows) {
        cmd = Command::new("explorer.exe");
        cmd.arg(&app.path);
    } else if cfg!(target_os = "macos") {
        cmd = Command::new("open");
        cmd.arg("-a").arg(&app.path);
    } else {
        let argv = exec_argv(app.exec.as_deref().ok_or_else(|| anyhow!("no Exec line"))?);
        let (prog, rest) = argv.split_first().ok_or_else(|| anyhow!("empty Exec line"))?;
        cmd = Command::new(prog);
        cmd.args(rest);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd.spawn().map(|_| ()).map_err(|e| anyhow!("could not start {}: {e}", app.name))
}

/// Looks `id` up in a fresh scan and launches it.
pub fn open_by_id(id: &str) -> Result<String> {
    let apps = scan();
    let Some(app) = apps.iter().find(|a| a.id == id) else {
        bail!("that app is not installed any more");
    };
    launch(app)?;
    Ok(app.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_files() {
        let t = "[Desktop Entry]\nType=Application\nName=Firefox\nExec=firefox %u\nNoDisplay=false\n[Desktop Action x]\nName=New\nExec=other\n";
        assert_eq!(parse_desktop(t), Some(("Firefox".into(), "firefox %u".into())));
        assert!(parse_desktop("[Desktop Entry]\nType=Application\nName=X\nExec=x\nNoDisplay=true\n").is_none());
        assert!(parse_desktop("[Desktop Entry]\nType=Link\nName=X\nExec=x\n").is_none());
        assert!(parse_desktop("[Desktop Entry]\nName=NoExec\n").is_none());
    }

    #[test]
    fn exec_lines() {
        assert_eq!(exec_argv("firefox %u"), ["firefox"]);
        assert_eq!(exec_argv(r#""/opt/My App/run" --flag "a b" %F"#), ["/opt/My App/run", "--flag", "a b"]);
        assert!(exec_argv("").is_empty());
    }

    #[test]
    fn ids_and_filtering() {
        assert_eq!(app_id(Path::new("/a/B")), app_id(Path::new("/a/b")));
        assert_ne!(app_id(Path::new("/a")), app_id(Path::new("/b")));
        assert!(skip_name("Uninstall Foo") && skip_name("Readme") && !skip_name("Notepad"));
    }

    #[test]
    fn feed_shape_and_sorted_scan() {
        let a = vec![App { id: "1".into(), name: "A".into(), path: "/a".into(), exec: None }];
        let j = feed_json(&a);
        assert_eq!(j["apps"][0]["name"], "A");
        assert_eq!(j["can_open"], true);
        let s = scan();
        assert!(s.windows(2).all(|w| w[0].name.to_lowercase() <= w[1].name.to_lowercase()));
        assert!(open_by_id("not-an-id").is_err());
    }
}
