//! Computer time: how long each app was in front (feed `sys-ctime`, action `sys.ctime`).
//!
//! Windows only (foreground window + last-input time). Off until switched on by the action
//! `sys.ctime` `{"enable": true}` (a tap on the widget); the switch and the per-day totals live in
//! `<data_dir>/computer-time.json`. The tracker thread starts on the first use of the feed or action
//! after the agent started and stops when tracking is switched off. Only the app's executable name is
//! stored, never window titles.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Idle time after which the computer counts as unused.
pub const IDLE_LIMIT_S: u64 = 120;
/// `RUSTBOX_CTIME_IDLE_S` overrides the idle limit (manual testing on an unattended machine).
fn idle_limit_s() -> u64 {
    std::env::var("RUSTBOX_CTIME_IDLE_S")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(IDLE_LIMIT_S)
}

const KEEP_DAYS: usize = 8;

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Store {
    pub enabled: bool,
    /// `YYYY-MM-DD` -> app name -> seconds.
    pub days: BTreeMap<String, BTreeMap<String, u64>>,
}

impl Store {
    pub fn load(path: &Path) -> Store {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn add(&mut self, date: &str, app: &str, secs: u64) {
        *self.days.entry(date.into()).or_default().entry(app.into()).or_default() += secs;
        while self.days.len() > KEEP_DAYS {
            let first = self.days.keys().next().cloned().unwrap();
            self.days.remove(&first);
        }
    }

    fn total(day: &BTreeMap<String, u64>) -> u64 {
        day.values().sum()
    }

    fn apps_of(days: &[&BTreeMap<String, u64>], limit: usize) -> Vec<Value> {
        let mut sum: BTreeMap<&str, u64> = BTreeMap::new();
        for d in days {
            for (k, v) in d.iter() {
                *sum.entry(k).or_default() += v;
            }
        }
        let mut v: Vec<_> = sum.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        v.into_iter()
            .take(limit)
            .map(|(n, s)| json!({"name": n, "sec": s}))
            .collect()
    }

    /// Feed document for `today` and the 7 days ending on it (`dates` newest last).
    pub fn summary(&self, dates: &[String; 7]) -> Value {
        let empty = BTreeMap::new();
        let day = |d: &String| self.days.get(d).unwrap_or(&empty);
        let all: Vec<&BTreeMap<String, u64>> = dates.iter().map(day).collect();
        let today = day(&dates[6]);
        json!({
            "supported": true,
            "enabled": self.enabled,
            "today": {"sec": Self::total(today), "apps": Self::apps_of(&[today], 12)},
            "week": {"sec": all.iter().map(|d| Self::total(d)).sum::<u64>(), "apps": Self::apps_of(&all, 12)},
            "days": dates.iter().map(|d| json!({"date": d, "sec": Self::total(day(d))})).collect::<Vec<_>>(),
        })
    }
}

/// `YYYY-MM-DD` for a day number counted from 1970-01-01 (civil calendar, proleptic Gregorian).
pub fn date_of_day(mut z: i64) -> String {
    z += 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", y + i64::from(m <= 2), m, d)
}

/// Day number of a civil date.
pub fn day_of_date(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn last_seven(today_day: i64) -> [String; 7] {
    std::array::from_fn(|i| date_of_day(today_day - 6 + i as i64))
}

pub struct Shared {
    pub path: PathBuf,
    pub store: Mutex<Store>,
    started: std::sync::atomic::AtomicBool,
}

impl Shared {
    pub fn new(data_dir: &Path) -> Arc<Shared> {
        let path = data_dir.join("computer-time.json");
        Arc::new(Shared {
            store: Mutex::new(Store::load(&path)),
            path,
            started: false.into(),
        })
    }

    pub fn set_enabled(&self, on: bool) -> Result<()> {
        let mut s = self.store.lock().unwrap();
        s.enabled = on;
        s.save(&self.path)
    }
}

/// Current local day number (None where unsupported).
pub fn today_day() -> Option<i64> {
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::GetLocalTime;
        let t = unsafe { GetLocalTime() };
        Some(day_of_date(t.wYear.into(), t.wMonth.into(), t.wDay.into()))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Executable name of the foreground window if the user was active within [`IDLE_LIMIT_S`].
pub fn foreground_app() -> Option<String> {
    #[cfg(windows)]
    {
        use windows::core::PWSTR;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::SystemInformation::GetTickCount;
        use windows::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
        unsafe {
            let mut li = LASTINPUTINFO {
                cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
                dwTime: 0,
            };
            if GetLastInputInfo(&mut li).as_bool() {
                let idle_ms = GetTickCount().wrapping_sub(li.dwTime) as u64;
                if idle_ms > idle_limit_s() * 1000 {
                    return None;
                }
            }
            let hwnd = GetForegroundWindow();
            if hwnd.0.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 520];
            let mut len = buf.len() as u32;
            let r = QueryFullProcessImageNameW(h, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut len);
            let _ = CloseHandle(h);
            r.ok()?;
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            let file = path.rsplit(['\\', '/']).next()?;
            Some(file.strip_suffix(".exe").or(file.strip_suffix(".EXE")).unwrap_or(file).to_string())
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Starts the tracker once (no-op where unsupported).
pub fn ensure_tracker(sh: &Arc<Shared>) {
    if today_day().is_none() || sh.started.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let sh = sh.clone();
    std::thread::Builder::new()
        .name("computer-time".into())
        .spawn(move || {
            let mut unsaved = 0u32;
            loop {
                std::thread::sleep(std::time::Duration::from_secs(2));
                let enabled = sh.store.lock().unwrap().enabled;
                if !enabled {
                    continue;
                }
                if let (Some(app), Some(day)) = (foreground_app(), today_day()) {
                    sh.store.lock().unwrap().add(&date_of_day(day), &app, 2);
                    unsaved += 1;
                }
                if unsaved >= 15 {
                    unsaved = 0;
                    let _ = sh.store.lock().unwrap().save(&sh.path);
                }
            }
        })
        .ok();
}

pub fn feed(sh: &Arc<Shared>) -> Value {
    let Some(day) = today_day() else {
        return json!({"supported": false});
    };
    ensure_tracker(sh);
    sh.store.lock().unwrap().summary(&last_seven(day))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Manual probe: `cargo test -p rustbox-agent foreground_probe -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn foreground_probe() {
        println!("today_day = {:?}, foreground = {:?}", today_day(), foreground_app());
    }

    #[test]
    fn calendar_round_trip() {
        assert_eq!(date_of_day(0), "1970-01-01");
        assert_eq!(date_of_day(day_of_date(2026, 12, 18)), "2026-12-18");
        assert_eq!(date_of_day(day_of_date(2024, 2, 29)), "2024-02-29");
        assert_eq!(day_of_date(2000, 3, 1) - day_of_date(2000, 2, 28), 2);
        let w = last_seven(day_of_date(2026, 3, 2));
        assert_eq!(w[0], "2026-02-24");
        assert_eq!(w[6], "2026-03-02");
    }

    #[test]
    fn totals_apps_and_pruning() {
        let mut s = Store { enabled: true, ..Store::default() };
        let w = last_seven(day_of_date(2026, 12, 18));
        s.add(&w[6], "chrome", 600);
        s.add(&w[6], "code", 1200);
        s.add(&w[6], "chrome", 60);
        s.add(&w[5], "chrome", 100);
        s.add("2000-01-01", "old", 5);
        let j = s.summary(&w);
        assert_eq!(j["today"]["sec"], 1860);
        assert_eq!(j["today"]["apps"][0]["name"], "code");
        assert_eq!(j["week"]["sec"], 1960);
        assert_eq!(j["week"]["apps"][0], json!({"name": "code", "sec": 1200}));
        assert_eq!(j["week"]["apps"][1], json!({"name": "chrome", "sec": 760}));
        assert_eq!(j["days"].as_array().unwrap().len(), 7);
        assert_eq!(j["days"][5]["sec"], 100);
        for i in 0..10 {
            s.add(&date_of_day(day_of_date(2027, 1, 1) + i), "x", 1);
        }
        assert_eq!(s.days.len(), KEEP_DAYS);
        assert!(!s.days.contains_key("2000-01-01"));
    }

    #[test]
    fn persistence_and_switch() {
        let dir = tempfile::tempdir().unwrap();
        let sh = Shared::new(dir.path());
        assert!(!sh.store.lock().unwrap().enabled);
        sh.set_enabled(true).unwrap();
        sh.store.lock().unwrap().add("2026-12-18", "a", 3);
        sh.store.lock().unwrap().save(&sh.path).unwrap();
        let again = Shared::new(dir.path());
        let s = again.store.lock().unwrap();
        assert!(s.enabled);
        assert_eq!(s.days["2026-12-18"]["a"], 3);
        assert_eq!(Store::load(&dir.path().join("missing.json")), Store::default());
    }
}
