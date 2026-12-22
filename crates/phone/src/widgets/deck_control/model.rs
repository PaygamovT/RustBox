//! Pure logic of the Control Deck widgets: item lines, arming (second tap), job states, layout.
//! The agent decides what may run; this file only mirrors its line format (see
//! `crates/agent/src/providers/deck_control/items.rs`).

use serde_json::Value;

use crate::core::layout::Rect;

pub const MAX_ITEMS: usize = 24;
/// Seconds a first tap on a destructive control stays armed (the agent allows 8 s).
pub const ARM_SECS: f64 = 4.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub label: String,
    pub parts: Vec<String>,
}

impl Entry {
    pub fn part(&self, i: usize) -> &str {
        self.parts.get(i).map(String::as_str).unwrap_or("")
    }
}

/// Fields per line and the field that must be non-empty (same rule as the agent).
fn shape(kind: &str) -> (usize, usize) {
    match kind {
        "snippets" => (3, 2),
        "workflow-runner" => (4, 1),
        _ => (3, 1),
    }
}

pub fn parse_items(kind: &str, lines: &[String]) -> Vec<Entry> {
    let (n, need) = shape(kind);
    lines
        .iter()
        .filter_map(|l| {
            let parts: Vec<String> = l.splitn(n, '|').map(|p| p.trim().to_string()).collect();
            if parts.get(need).is_none_or(|p| p.is_empty()) {
                return None;
            }
            Some(Entry { label: parts[0].clone(), parts: parts[1..].to_vec() })
        })
        .take(MAX_ITEMS)
        .collect()
}

/// The icon field of an entry, when the kind has one.
pub fn icon_of(kind: &str, e: &Entry) -> String {
    let i = match kind {
        "snippets" => 0,
        "task-runner" | "dev-servers" | "workflow-runner" | "services" => return String::new(),
        _ => 1,
    };
    e.part(i).to_string()
}

/// Second-tap confirmation of one control at a time.
#[derive(Debug, Default)]
pub struct Armed {
    key: Option<(String, f64)>,
}

impl Armed {
    /// First tap arms and returns `false`; a second tap on the same key within [`ARM_SECS`]
    /// returns `true` (the action is then sent with `confirm`).
    pub fn tap(&mut self, key: &str, now: f64) -> bool {
        if self.is_armed(key, now) {
            self.key = None;
            return true;
        }
        self.key = Some((key.to_string(), now + ARM_SECS));
        false
    }

    pub fn is_armed(&self, key: &str, now: f64) -> bool {
        self.key.as_ref().is_some_and(|(k, until)| k == key && now < *until)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Running,
    Ok,
    Fail,
    Stopped,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JobView {
    pub state: JobState,
    pub code: Option<i64>,
    pub since_ms: u64,
    pub tail: String,
}

/// The job `<widget id>:<index>` out of a `deck-jobs` feed sample.
pub fn job(data: &Value, widget_id: &str, index: usize) -> Option<JobView> {
    let j = data.get("jobs")?.get(format!("{widget_id}:{index}"))?;
    let state = match j.get("state")?.as_str()? {
        "running" => JobState::Running,
        "ok" => JobState::Ok,
        "fail" => JobState::Fail,
        _ => JobState::Stopped,
    };
    Some(JobView {
        state,
        code: j.get("code").and_then(Value::as_i64),
        since_ms: j.get("since_ms").and_then(Value::as_u64).unwrap_or(0),
        tail: j.get("tail").and_then(Value::as_str).unwrap_or("").to_string(),
    })
}

pub fn ago(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..=4 => "just now".into(),
        5..=59 => format!("{s} s ago"),
        60..=3599 => format!("{} min ago", s / 60),
        _ => format!("{} h ago", s / 3600),
    }
}

/// One line describing a job for a status line.
pub fn job_text(j: &JobView, verb_ok: &str) -> String {
    match j.state {
        JobState::Running => "running...".into(),
        JobState::Ok => format!("{verb_ok} {}", ago(j.since_ms)),
        JobState::Fail => match j.code {
            Some(c) => format!("failed (code {c}) {}", ago(j.since_ms)),
            None => format!("failed {}", ago(j.since_ms)),
        },
        JobState::Stopped => format!("stopped {}", ago(j.since_ms)),
    }
}

/// `n` cells in `cols` columns inside `r`, square-ish, never taller than `1.8 x` their width.
pub fn grid(r: Rect, n: usize, cols: usize) -> Vec<Rect> {
    if n == 0 {
        return Vec::new();
    }
    let cols = cols.clamp(1, n);
    let rows = n.div_ceil(cols);
    let gap = 6.0;
    let cw = (r.w - gap * (cols as f32 - 1.0)) / cols as f32;
    let ch = ((r.h - gap * (rows as f32 - 1.0)) / rows as f32).min(cw * 1.8).max(10.0);
    (0..n)
        .map(|i| Rect::new(r.x + (i % cols) as f32 * (cw + gap), r.y + (i / cols) as f32 * (ch + gap), cw, ch))
        .collect()
}

/// `n` full-width rows inside `r`: as tall as `max_h` allows, shrunk (down to 26) to fit more of
/// them; rows that still do not fit are cut off.
pub fn rows(r: Rect, n: usize, max_h: f32) -> Vec<Rect> {
    let gap = 5.0;
    let fit = (r.h - gap * (n.max(1) as f32 - 1.0)) / n.max(1) as f32;
    let h = fit.clamp(26.0, max_h.max(26.0));
    (0..n)
        .map(|i| Rect::new(r.x, r.y + i as f32 * (h + gap), r.w, h))
        .take_while(|c| c.bottom() <= r.bottom() + 0.5 || c.y < r.y + 1.0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn l(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn items_match_the_agent_rule() {
        let it = parse_items("hotkeys", &l(&["Copy | ctrl+c | 📋", "", "bad", "B |", "C | x"]));
        assert_eq!(it.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(), ["Copy", "C"]);
        assert_eq!(icon_of("hotkeys", &it[0]), "📋");
        let s = parse_items("snippets", &l(&["Mail | ✉ | a|b", "NoText | x"]));
        assert_eq!(s.len(), 1);
        assert_eq!(icon_of("snippets", &s[0]), "✉");
        assert_eq!(s[0].part(1), "a|b");
        assert_eq!(parse_items("workflow-runner", &l(&["CI | o/r | ci.yml | main"]))[0].part(2), "main");
        assert_eq!(parse_items("app-dock", &vec!["a | b".to_string(); 50]).len(), MAX_ITEMS);
    }

    #[test]
    fn second_tap_confirms_only_the_same_key_in_time() {
        let mut a = Armed::default();
        assert!(!a.tap("x", 0.0));
        assert!(a.is_armed("x", 3.9) && !a.is_armed("x", 4.1) && !a.is_armed("y", 1.0));
        assert!(a.tap("x", 1.0));
        assert!(!a.is_armed("x", 1.1), "confirming disarms");
        assert!(!a.tap("x", 2.0));
        assert!(!a.tap("y", 3.0), "another control re-arms instead");
        assert!(!a.tap("y", 8.0), "expired");
        assert!(a.tap("y", 9.0));
    }

    #[test]
    fn jobs_are_read_by_widget_and_index() {
        let d = json!({"jobs": {"w1:0": {"state": "fail", "code": 3, "since_ms": 90_000, "tail": "boom"}, "w1:1": {"state": "running"}}});
        let j = job(&d, "w1", 0).unwrap();
        assert_eq!((j.state, j.code), (JobState::Fail, Some(3)));
        assert_eq!(job_text(&j, "passed"), "failed (code 3) 1 min ago");
        assert_eq!(job(&d, "w1", 1).unwrap().state, JobState::Running);
        assert!(job(&d, "w2", 0).is_none() && job(&json!({}), "w1", 0).is_none());
        assert_eq!(ago(2000), "just now");
    }

    #[test]
    fn layouts_stay_inside() {
        let r = Rect::new(0.0, 0.0, 300.0, 200.0);
        let g = grid(r, 7, 3);
        assert_eq!(g.len(), 7);
        assert!(g.iter().all(|c| c.right() <= 300.5 && c.bottom() <= 200.5));
        let rs = rows(r, 20, 40.0);
        assert!(rs.len() < 20 && rs.iter().all(|c| c.bottom() <= 200.5));
        assert_eq!(rows(Rect::new(0.0, 0.0, 100.0, 20.0), 3, 40.0).len(), 1, "always show the first row");
    }
}
