//! Claude's limits from the Claude desktop app. While it runs, it notes every quarter of an hour
//! what its own usage card shows, in `plan-usage-history.json`. Note that small file costs
//! nothing: no request, no prompt, no other program. The file is not documented, so anything
//! unexpected in it only means that the other sources are asked as before.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;

const FILE: &str = "plan-usage-history.json";
/// Records this close to each other leave little doubt about when a window began.
const REGULAR_MS: i64 = 20 * 60_000;
const FIVE_HOURS_MS: i64 = 5 * 3_600_000;
const TEN_MINUTES_MS: i64 = 10 * 60_000;

/// The newest record: percent used, and when the five-hour window ends, as far as that shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub at: i64,
    /// The organisation the app is signed in to.
    pub org: String,
    pub five_hour: f64,
    pub weekly: f64,
    /// Give or take a quarter of an hour.
    pub resets_about: Option<i64>,
}

/// The file as it was read last; it is read again only after it changed.
#[derive(Default)]
pub struct AppFile {
    seen: Option<(PathBuf, SystemTime)>,
    note: Option<Note>,
}

impl AppFile {
    pub fn note(&mut self, dirs: &[PathBuf]) -> Option<Note> {
        let newest = dirs
            .iter()
            .map(|d| d.join(FILE))
            .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
            .max_by_key(|(t, _)| *t);
        let Some((time, path)) = newest else {
            *self = AppFile::default();
            return None;
        };
        if self.seen.as_ref().is_none_or(|(p, t)| *p != path || *t != time) {
            self.note = read(&path);
            self.seen = Some((path, time));
        }
        self.note.clone()
    }
}

fn read(path: &Path) -> Option<Note> {
    const MAX: u64 = 4 << 20;
    if path.metadata().ok()?.len() > MAX {
        return None;
    }
    parse(&serde_json::from_slice(&std::fs::read(path).ok()?).ok()?)
}

/// `{"samples": [{"t": <unix ms>, "org": "...", "u": {"fh": 66, "sd": 9}}, ...]}`, oldest first;
/// `fh` and `sd` are the percentages of the five-hour and of the weekly limit.
pub fn parse(file: &Value) -> Option<Note> {
    let all = file["samples"].as_array()?;
    let org = all.last()?["org"].as_str()?;
    let percent = |v: &Value| v.as_f64().filter(|p| (0.0..=100.0).contains(p));
    // the app may have been signed in to another account before
    let mine: Vec<(i64, f64, f64)> = all
        .iter()
        .filter(|s| s["org"] == org)
        .filter_map(|s| Some((s["t"].as_i64()?, percent(&s["u"]["fh"])?, percent(&s["u"]["sd"])?)))
        .collect();
    let (at, five_hour, weekly) = *mine.last().filter(|s| s.0 == all.last().map_or(0, |l| l["t"].as_i64().unwrap_or(0)))?;
    Some(Note { at, org: org.into(), five_hour, weekly, resets_about: window_end(&mine) })
}

/// The five-hour window began between the last record of nothing used (or of more used, in the
/// window before) and the one after it; Claude counts from the ten minutes before the first
/// message.
fn window_end(samples: &[(i64, f64, f64)]) -> Option<i64> {
    let last = samples.last()?;
    if last.1 <= 0.0 {
        return None;
    }
    let (before, first) = samples.windows(2).rev().map(|w| (w[0], w[1])).find(|(a, b)| a.1 <= 0.0 || b.1 < a.1)?;
    let begin = before.0 - before.0.rem_euclid(TEN_MINUTES_MS);
    (first.0 - before.0 <= REGULAR_MS && last.0 < begin + FIVE_HOURS_MS).then_some(begin + FIVE_HOURS_MS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const T: i64 = 1_798_178_665_000; // 15:04:25 in Seoul
    fn at(quarter: i64, fh: f64, sd: f64) -> Value {
        json!({"t": T + quarter * 900_000, "org": "me", "u": {"fh": fh, "sd": sd}})
    }

    #[test]
    fn newest_record_and_the_end_of_its_window() {
        let f = json!({"version": 2, "samples": [
            {"t": T - 9_000_000, "org": "other", "u": {"fh": 100, "sd": 100}},
            at(-1, 19.0, 99.0), at(0, 0.0, 0.0), at(1, 8.0, 1.0), at(2, 9.0, 2.0), at(3, 66.0, 9.0)]});
        let r = parse(&f).unwrap();
        assert_eq!((r.at, r.five_hour, r.weekly), (T + 2_700_000, 66.0, 9.0));
        // first message after 15:04: the window counts from 15:00 and ends at 20:00
        assert_eq!(r.resets_about, Some(1_798_178_400_000 + FIVE_HOURS_MS));
    }

    #[test]
    fn a_window_that_follows_another_one_directly() {
        let f = json!({"samples": [at(0, 80.0, 5.0), at(1, 3.0, 6.0), at(2, 7.0, 6.0)]});
        assert_eq!(parse(&f).unwrap().resets_about, Some(1_798_178_400_000 + FIVE_HOURS_MS));
        // nothing used: no window
        let f = json!({"samples": [at(0, 80.0, 5.0), at(1, 0.0, 6.0)]});
        assert_eq!(parse(&f).unwrap().resets_about, None);
        // the app was closed when it began, or for the whole time
        let f = json!({"samples": [at(0, 0.0, 5.0), at(9, 40.0, 6.0)]});
        assert_eq!(parse(&f).unwrap().resets_about, None);
        let f = json!({"samples": [at(1, 40.0, 6.0)]});
        assert_eq!(parse(&f).unwrap().resets_about, None);
    }

    #[test]
    fn other_formats_give_nothing() {
        for f in [
            json!({}),
            json!({"samples": []}),
            json!({"samples": [{"t": 1, "org": "me", "u": {}}]}),
            json!({"samples": [{"t": 1, "org": "me", "u": {"fh": 900, "sd": 1}}]}),
            // a new kind of record at the end: do not fall back to an old one
            json!({"samples": [at(0, 5.0, 5.0), {"t": T + 900_000, "org": "me", "u": {"five": 1}}]}),
        ] {
            assert_eq!(parse(&f), None, "{f}");
        }
    }

    #[test]
    fn the_file_is_read_again_only_when_it_changed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let dirs = [dir.path().join("missing"), dir.path().to_path_buf()];
        let mut f = AppFile::default();
        assert_eq!(f.note(&dirs), None);
        std::fs::write(&path, json!({"samples": [at(0, 5.0, 1.0)]}).to_string()).unwrap();
        assert_eq!(f.note(&dirs).unwrap().five_hour, 5.0);
        let time = path.metadata().unwrap().modified().unwrap();
        let write = |text: String, time| {
            std::fs::write(&path, text).unwrap();
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        };
        write(json!({"samples": [at(1, 9.0, 1.0)]}).to_string(), time);
        assert_eq!(f.note(&dirs).unwrap().five_hour, 5.0, "same time: not read");
        write(json!({"samples": [at(1, 9.0, 1.0)]}).to_string(), time + std::time::Duration::from_secs(900));
        assert_eq!(f.note(&dirs).unwrap().five_hour, 9.0);
        write("half a fi".into(), time + std::time::Duration::from_secs(1800));
        assert_eq!(f.note(&dirs), None);
    }
}
