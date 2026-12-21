//! Laptop panel brightness on Linux: `/sys/class/backlight` for reading, `brightnessctl` for
//! writing (it handles the permission through logind), a direct sysfs write as the last resort.
//! macOS has no stock command line for it: not supported there.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};

use super::{run, Cmd, Os};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Panel {
    pub id: String,
    pub level: u8,
}

/// Percent of `cur` in `0..=max`.
pub fn percent(cur: u64, max: u64) -> u8 {
    if max == 0 {
        return 0;
    }
    ((cur.min(max) * 100 + max / 2) / max).min(100) as u8
}

/// Raw value for `pct` percent (at least 1 so the panel never goes fully black).
pub fn raw_for(pct: u8, max: u64) -> u64 {
    (u64::from(pct.min(100)) * max / 100).max(1).min(max.max(1))
}

/// Backlight directory names are device names (`intel_backlight`), never paths.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() < 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
        && !id.contains("..")
}

fn read_num(p: &Path) -> Option<u64> {
    std::fs::read_to_string(p).ok()?.trim().parse().ok()
}

/// Panels under `root` (`/sys/class/backlight`).
pub fn list_in(root: &Path) -> Vec<Panel> {
    let Ok(rd) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut v: Vec<Panel> = rd
        .flatten()
        .filter_map(|e| {
            let dir = e.path();
            let max = read_num(&dir.join("max_brightness"))?;
            let cur = read_num(&dir.join("brightness"))?;
            Some(Panel {
                id: e.file_name().to_string_lossy().into_owned(),
                level: percent(cur, max),
            })
        })
        .collect();
    v.sort_by(|a, b| a.id.cmp(&b.id));
    v
}

pub fn set_in(root: &Path, id: &str, pct: u8) -> Result<()> {
    if !valid_id(id) {
        bail!("bad panel id");
    }
    let dir: PathBuf = root.join(id);
    let max = read_num(&dir.join("max_brightness"))
        .ok_or_else(|| anyhow!("that panel is not present"))?;
    std::fs::write(dir.join("brightness"), raw_for(pct, max).to_string()).map_err(|e| {
        anyhow!("cannot write the brightness ({e}); install brightnessctl or add a udev rule")
    })
}

pub fn brightnessctl_cmd(id: &str, pct: u8) -> Cmd {
    Cmd {
        program: "brightnessctl".into(),
        args: vec![
            "-d".into(),
            id.into(),
            "set".into(),
            format!("{}%", pct.clamp(1, 100)),
        ],
    }
}

const ROOT: &str = "/sys/class/backlight";

pub fn list() -> Result<Vec<Panel>> {
    if Os::current() != Os::Linux {
        bail!("brightness control is only supported on Windows and Linux");
    }
    Ok(list_in(Path::new(ROOT)))
}

pub fn set(id: &str, pct: u8) -> Result<()> {
    if Os::current() != Os::Linux {
        bail!("brightness control is only supported on Windows and Linux");
    }
    if !valid_id(id) {
        bail!("bad panel id");
    }
    if run(&brightnessctl_cmd(id, pct), Duration::from_secs(3)).is_ok() {
        return Ok(());
    }
    set_in(Path::new(ROOT), id, pct)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaling() {
        assert_eq!(percent(0, 0), 0);
        assert_eq!(percent(50, 200), 25);
        assert_eq!(percent(999, 100), 100);
        assert_eq!(raw_for(0, 255), 1);
        assert_eq!(raw_for(100, 255), 255);
        assert_eq!(raw_for(50, 96000), 48000);
    }

    #[test]
    fn ids() {
        assert!(valid_id("intel_backlight"));
        assert!(!valid_id("../etc"));
        assert!(!valid_id("a/b"));
        assert!(!valid_id(""));
    }

    #[test]
    fn sysfs_roundtrip_in_a_temp_dir() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("panel0");
        std::fs::create_dir(&d).unwrap();
        std::fs::write(d.join("max_brightness"), "200\n").unwrap();
        std::fs::write(d.join("brightness"), "100\n").unwrap();
        assert_eq!(
            list_in(t.path()),
            [Panel {
                id: "panel0".into(),
                level: 50
            }]
        );
        set_in(t.path(), "panel0", 25).unwrap();
        assert_eq!(list_in(t.path())[0].level, 25);
        assert!(set_in(t.path(), "../x", 5).is_err());
        assert!(set_in(t.path(), "missing", 5).is_err());
        assert_eq!(brightnessctl_cmd("p", 0).args[3], "1%");
    }
}
