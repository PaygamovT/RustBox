//! Claude's limits from Claude Code itself: `claude -p /usage` answers locally (no model call, no
//! cost) and keeps its own sign-in fresh. Used when the usage endpoint refuses to answer us.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use chrono::{Datelike, NaiveDate, TimeZone};
use serde_json::Value;

use super::quotas::limit;

const TIMEOUT: Duration = Duration::from_secs(40);

/// `claude` on the PATH, else where its installers put it.
pub fn find() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) { &["claude.exe", "claude.cmd"] } else { &["claude"] };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".local/bin"));
    }
    if let Some(cfg) = dirs::config_dir().filter(|_| cfg!(windows)) {
        dirs.push(cfg.join("npm"));
    }
    dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

/// Run `/usage` and return the limits. Blocks for several seconds.
pub fn limits(cli: &Path, data_dir: &Path, now: i64) -> Result<Vec<Value>> {
    // an empty folder of our own: no project settings, and no hooks (ours would report a session)
    let dir = data_dir.join("claude-usage");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("settings.json"), r#"{"disableAllHooks":true}"#)?;
    let mut cmd = Command::new(cli);
    cmd.args(["-p", "/usage", "--output-format", "json", "--model", "haiku"])
        .args(["--no-session-persistence", "--strict-mcp-config", "--settings", "settings.json"])
        .current_dir(&dir)
        .env_remove("CLAUDECODE")
        .env_remove("CLAUDE_CODE_ENTRYPOINT")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    let mut child = cmd.spawn().context("cannot start Claude Code")?;
    let mut out = child.stdout.take().context("no output")?;
    let reader = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = out.by_ref().take(1 << 20).read_to_end(&mut s);
        s
    });
    let start = Instant::now();
    while child.try_wait()?.is_none() {
        if start.elapsed() > TIMEOUT {
            kill_tree(&mut child);
            bail!("Claude Code did not answer");
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    let bytes = reader.join().unwrap_or_default();
    let v: Value = serde_json::from_slice(&bytes).context("Claude Code sent no JSON")?;
    let found = parse(v["result"].as_str().unwrap_or(""), now);
    if found.is_empty() {
        bail!("Claude Code reported no limits");
    }
    Ok(found)
}

/// The npm version is a script that starts node: stop both.
fn kill_tree(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Lines such as `Current session: 11% used · 1h 48m of 5h · resets Dec 24, 2:10am (Asia/Seoul)`
/// and `Current week (all models): 60% used · day 3 of 7 · resets Dec 28, 5pm (Asia/Seoul)`.
pub fn parse(text: &str, now: i64) -> Vec<Value> {
    let mut out = Vec::new();
    for line in text.lines().map(str::trim) {
        let Some((head, rest)) = line.split_once(':') else { continue };
        let Some(pct) = rest.split_once("% used").and_then(|(n, _)| n.trim().parse::<f64>().ok()) else { continue };
        let (label, window) = match head.strip_prefix("Current ") {
            Some("session") => ("5-hour session".to_string(), 18_000),
            Some("week (all models)") | Some("week") => ("Weekly".into(), 604_800),
            Some(w) => match w.strip_prefix("week (").and_then(|m| m.strip_suffix(')')) {
                Some(model) => (format!("Weekly · {}", model.trim_end_matches(" only")), 604_800),
                None => continue,
            },
            None => continue,
        };
        let resets = rest.split_once("resets ").and_then(|(_, r)| reset_ms(r, now));
        out.push(limit(&label, pct, resets, Some(window), None, None));
    }
    out
}

/// `Dec 24, 2:10am (Asia/Seoul)` or `2:10am (Asia/Seoul)` as unix ms.
fn reset_ms(text: &str, now: i64) -> Option<i64> {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let (when, zone) = text.split_once('(')?;
    let tz: chrono_tz::Tz = zone.split(')').next()?.trim().parse().ok()?;
    let when = when.trim().to_lowercase();
    let (date, clock) = match when.rsplit_once(", ") {
        Some((d, c)) => (Some(d.to_string()), c.to_string()),
        None => (None, when),
    };
    let pm = clock.ends_with("pm");
    let digits = clock.strip_suffix("am").or_else(|| clock.strip_suffix("pm"))?.trim();
    let (h, m) = digits.split_once(':').unwrap_or((digits, "0"));
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    let hour = h % 12 + if pm { 12 } else { 0 };
    let today = tz.timestamp_millis_opt(now).single()?.date_naive();
    let at = |d: NaiveDate| Some(tz.from_local_datetime(&d.and_hms_opt(hour, m, 0)?).earliest()?.timestamp_millis());
    match date {
        Some(d) => {
            let mut parts = d.split_whitespace();
            let name = parts.next()?;
            let month = MONTHS.iter().position(|n| name.starts_with(n))? as u32 + 1;
            let day: u32 = parts.next()?.parse().ok()?;
            // the year is not printed: a reset is never far in the past
            let this = at(NaiveDate::from_ymd_opt(today.year(), month, day)?)?;
            if this < now - 86_400_000 {
                return at(NaiveDate::from_ymd_opt(today.year() + 1, month, day)?);
            }
            Some(this)
        }
        None => at(today).filter(|t| *t > now).or_else(|| at(today.succ_opt()?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::util::iso_ms;

    #[test]
    fn reads_the_usage_screen() {
        let now = iso_ms("2026-12-23T14:00:00Z").unwrap();
        let text = "You are currently using your subscription\n\n\
            Current session: 11% used · 1h 48m of 5h · resets Dec 24, 2:10am (Asia/Seoul)\n\
            Current week (all models): 60% used · day 3 of 7 · resets Dec 28, 5pm (Asia/Seoul)\n\
            Current week (Opus): 7% used\n\n  94%  Start fresh when you switch tasks";
        let l = parse(text, now);
        assert_eq!(l.len(), 3);
        assert_eq!((l[0]["label"].as_str(), l[0]["percent"].as_f64()), (Some("5-hour session"), Some(11.0)));
        assert_eq!(l[0]["resets_at"].as_i64(), iso_ms("2026-12-23T17:10:00Z"));
        assert_eq!(l[1]["resets_at"].as_i64(), iso_ms("2026-12-28T08:00:00Z"));
        assert_eq!((l[1]["label"].as_str(), l[1]["window_s"].as_i64()), (Some("Weekly"), Some(604_800)));
        assert_eq!(l[2]["label"], "Weekly · Opus");
        assert!(l[2]["resets_at"].is_null());
    }

    #[test]
    fn reset_times_without_a_date_or_over_new_year() {
        let now = iso_ms("2026-12-31T14:00:00Z").unwrap(); // 23:00 in Seoul
        assert_eq!(reset_ms("2:10am (Asia/Seoul)", now), iso_ms("2026-12-31T17:10:00Z"));
        assert_eq!(reset_ms("Jan 2, 12am (Asia/Seoul)", now), iso_ms("2027-01-01T15:00:00Z"));
        assert_eq!(reset_ms("12:30pm (UTC)", now), iso_ms("2027-01-01T12:30:00Z"));
        assert_eq!(reset_ms("soon", now), None);
        assert!(parse("nothing here", now).is_empty());
    }
}
