//! Pomodoro state machine (pure). The widget stores an *anchor* (`PomoState`) in its widget-data
//! document; what the user sees is `replay(anchor, now)`, so a step that ends while nobody touches
//! the phone still advances, counts and (on the next tap) lands in the history.

use std::collections::BTreeMap;

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Focus,
    Break,
    Long,
}

impl Kind {
    pub fn code(self) -> &'static str {
        match self {
            Kind::Focus => "f",
            Kind::Break => "b",
            Kind::Long => "l",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub kind: Kind,
    pub ms: i64,
}

/// Parsed sequence text.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub steps: Option<Vec<Step>>,
    /// The part that was not understood.
    pub bad: Option<String>,
}

fn kind_of(word: &str) -> Option<Kind> {
    match word {
        "focus" | "work" | "f" => Some(Kind::Focus),
        "short break" | "shortbreak" | "break" | "b" | "s" | "short" => Some(Kind::Break),
        "long break" | "longbreak" | "long" | "l" => Some(Kind::Long),
        _ => None,
    }
}

/// `"25 focus, 5 break, 25 focus, 15 long"` (also `focus 25`, `25 min long break`).
pub fn parse_sequence(text: &str) -> Parsed {
    let mut steps = Vec::new();
    for raw in text.split([',', ';', '\n']) {
        let part = raw.trim();
        if part.is_empty() {
            continue;
        }
        let bad = |why: &str| Parsed {
            steps: None,
            bad: Some(if why.is_empty() { part.to_string() } else { why.to_string() }),
        };
        let lower = part.to_lowercase();
        let Some(start) = lower.find(|c: char| c.is_ascii_digit()) else {
            return bad("");
        };
        let digits: String = lower[start..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if digits.len() > 3 {
            return bad("");
        }
        let min: i64 = digits.parse().unwrap_or(0);
        let before = lower[..start].trim();
        let mut after = lower[start + digits.len()..].trim();
        for unit in ["minutes", "minute", "min", "m"] {
            if let Some(rest) = after.strip_prefix(unit) {
                after = rest.trim();
                break;
            }
        }
        // the kind word is on exactly one side of the number
        let word = match (before.is_empty(), after.is_empty()) {
            (false, true) => before,
            (true, false) => after,
            _ => return bad(""),
        };
        let Some(kind) = kind_of(&word.split_whitespace().collect::<Vec<_>>().join(" ")) else {
            return bad("");
        };
        if !(1..=600).contains(&min) {
            return bad("");
        }
        steps.push(Step { kind, ms: min * 60_000 });
        if steps.len() > 48 {
            return bad("more than 48 steps");
        }
    }
    Parsed {
        steps: (!steps.is_empty()).then_some(steps),
        bad: None,
    }
}

/// Everything configured through options.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// 0 = keep going forever.
    pub rounds: u32,
    /// Wait for a tap before every step.
    pub tap_to_start: bool,
    pub bad: Option<String>,
}

impl Plan {
    /// Builds the plan from option values (the originals' defaults and limits).
    #[allow(clippy::too_many_arguments)]
    pub fn from_options(
        focus: f64,
        brk: f64,
        long_every: f64,
        long_break: f64,
        sequence: &str,
        rounds: f64,
        tap_to_start: bool,
    ) -> Plan {
        let minutes = |v: f64, d: f64, max: f64| {
            let v = if v >= 1.0 { v } else { d };
            (v.min(max) as i64) * 60_000
        };
        let parsed = parse_sequence(sequence);
        let every = (long_every.floor().max(0.0) as u32).min(12);
        let steps = parsed.steps.unwrap_or_else(|| {
            let f = Step { kind: Kind::Focus, ms: minutes(focus, 25.0, 180.0) };
            let b = Step { kind: Kind::Break, ms: minutes(brk, 5.0, 60.0) };
            let l = Step { kind: Kind::Long, ms: minutes(long_break, 15.0, 120.0) };
            if every == 0 {
                vec![f, b]
            } else {
                (0..every)
                    .flat_map(|i| [f, if i == every - 1 { l } else { b }])
                    .collect()
            }
        });
        Plan {
            steps,
            rounds: (rounds.floor().max(0.0) as u32).min(99),
            tap_to_start,
            bad: parsed.bad,
        }
    }

    /// Identifies the sequence: a changed plan restarts the timer.
    pub fn sig(&self) -> String {
        let mut s: String = self
            .steps
            .iter()
            .map(|st| format!("{}{}", st.kind.code(), st.ms / 60_000))
            .collect::<Vec<_>>()
            .join(" ");
        s.push_str(&format!("/{}", self.rounds));
        if self.tap_to_start {
            s.push_str("/tap");
        }
        s
    }

    pub fn focus_total(&self) -> usize {
        self.steps.iter().filter(|s| s.kind == Kind::Focus).count()
    }
}

/// The persisted anchor.
#[derive(Debug, Clone, PartialEq)]
pub struct PomoState {
    pub sig: String,
    pub step: usize,
    pub round: u32,
    /// When the running step ends.
    pub ends_at: Option<i64>,
    /// Time left of a paused / not yet started step.
    pub left: i64,
    /// `YYYY-MM-DD` the `count` belongs to.
    pub day: String,
    pub count: u32,
    /// Finished focus minutes per `YYYY-MM-DD` (last 7 days).
    pub hist: BTreeMap<String, u32>,
}

impl PomoState {
    pub fn fresh(plan: &Plan, today: &str) -> PomoState {
        PomoState {
            sig: plan.sig(),
            step: 0,
            round: 0,
            ends_at: None,
            left: plan.steps[0].ms,
            day: today.to_string(),
            count: 0,
            hist: BTreeMap::new(),
        }
    }

    /// Reads the stored document; a missing/foreign/outdated one gives a fresh state.
    pub fn load(doc: Option<&Value>, plan: &Plan, today: &str) -> PomoState {
        let mut st = PomoState::fresh(plan, today);
        let Some(d) = doc.and_then(Value::as_object) else {
            return st;
        };
        if d.get("sig").and_then(Value::as_str) != Some(&st.sig) {
            // a changed sequence restarts, but the history stays
            if let Some(h) = d.get("hist") {
                st.hist = read_hist(h);
            }
            return st;
        }
        st.step = d.get("step").and_then(Value::as_u64).unwrap_or(0) as usize;
        if st.step >= plan.steps.len() {
            st.step = 0;
        }
        st.round = d.get("round").and_then(Value::as_u64).unwrap_or(0) as u32;
        st.ends_at = d.get("endsAt").and_then(Value::as_i64);
        st.left = d
            .get("left")
            .and_then(Value::as_i64)
            .unwrap_or(plan.steps[st.step].ms);
        st.day = d
            .get("day")
            .and_then(Value::as_str)
            .unwrap_or(today)
            .to_string();
        st.count = d.get("count").and_then(Value::as_u64).unwrap_or(0) as u32;
        if let Some(h) = d.get("hist") {
            st.hist = read_hist(h);
        }
        st
    }

    pub fn to_json(&self) -> Value {
        json!({
            "sig": self.sig, "step": self.step, "round": self.round, "endsAt": self.ends_at,
            "left": self.left, "day": self.day, "count": self.count, "hist": self.hist,
        })
    }
}

fn read_hist(v: &Value) -> BTreeMap<String, u32> {
    v.as_object()
        .map(|o| {
            o.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_u64()? as u32)))
                .collect()
        })
        .unwrap_or_default()
}

/// A focus step that finished.
#[derive(Debug, Clone, PartialEq)]
pub struct Completion {
    pub end_ms: i64,
    pub minutes: u32,
}

/// Outcome of [`replay`].
#[derive(Debug, Clone, PartialEq)]
pub struct Replayed {
    pub state: PomoState,
    pub completed: Vec<Completion>,
    /// End of the most recent finished step (for the "step over" alert).
    pub last_end: Option<i64>,
    /// The final round of a limited sequence just ended.
    pub finished: bool,
}

fn next_step(plan: &Plan, st: &mut PomoState) -> bool {
    st.step += 1;
    if st.step >= plan.steps.len() {
        st.step = 0;
        st.round += 1;
    }
    st.left = plan.steps[st.step].ms;
    let finished = plan.rounds > 0 && st.round >= plan.rounds;
    if finished {
        st.round = 0;
    }
    finished
}

/// Plays every step that ended before `now`. `day_of` maps an instant to its local `YYYY-MM-DD`.
pub fn replay(
    plan: &Plan,
    anchor: &PomoState,
    now: i64,
    day_of: &dyn Fn(i64) -> String,
) -> Replayed {
    let mut st = anchor.clone();
    let mut completed = Vec::new();
    let (mut last_end, mut finished_any) = (None, false);
    let mut guard = 0;
    while let Some(end) = st.ends_at {
        if end > now || guard > 5000 {
            break;
        }
        guard += 1;
        if plan.steps[st.step].kind == Kind::Focus {
            let d = day_of(end);
            if d != st.day {
                st.day = d;
                st.count = 0;
            }
            st.count += 1;
            completed.push(Completion {
                end_ms: end,
                minutes: (plan.steps[st.step].ms / 60_000) as u32,
            });
        }
        last_end = Some(end);
        let finished = next_step(plan, &mut st);
        finished_any |= finished;
        st.ends_at = if finished || plan.tap_to_start {
            None
        } else {
            Some(end + st.left)
        };
    }
    let today = day_of(now);
    if st.day != today {
        st.day = today;
        st.count = 0;
    }
    Replayed {
        state: st,
        completed,
        last_end,
        finished: finished_any,
    }
}

/// Adds completions to the history and drops days older than 7.
pub fn add_history(st: &mut PomoState, done: &[Completion], day_of: &dyn Fn(i64) -> String) {
    for c in done {
        *st.hist.entry(day_of(c.end_ms)).or_insert(0) += c.minutes;
    }
    while st.hist.len() > 7 {
        let first = st.hist.keys().next().cloned().unwrap_or_default();
        st.hist.remove(&first);
    }
}

/// Time left of the current step.
pub fn remaining(st: &PomoState, now: i64) -> i64 {
    st.ends_at.map_or(st.left, |e| (e - now).max(0))
}

/// Play / pause.
pub fn toggle(st: &mut PomoState, now: i64) {
    match st.ends_at {
        Some(e) => {
            st.left = (e - now).max(0);
            st.ends_at = None;
        }
        None => st.ends_at = Some(now + st.left),
    }
}

/// Restart this step; pressed again on a step that did not start, back to the sequence start.
pub fn reset(plan: &Plan, st: &mut PomoState) {
    if st.ends_at.is_none() && st.left == plan.steps[st.step].ms {
        st.step = 0;
        st.round = 0;
    }
    st.ends_at = None;
    st.left = plan.steps[st.step].ms;
}

/// Manual skip: the next step, not started, not counted.
pub fn skip(plan: &Plan, st: &mut PomoState) {
    next_step(plan, st);
    st.ends_at = None;
}

/// `Focus 2/4`, `Break`, `Long break`.
pub fn step_label(plan: &Plan, step: usize) -> String {
    match plan.steps[step].kind {
        Kind::Long => "Long break".into(),
        Kind::Break => "Break".into(),
        Kind::Focus => {
            let n = plan.steps[..=step]
                .iter()
                .filter(|s| s.kind == Kind::Focus)
                .count();
            if plan.focus_total() > 1 {
                format!("Focus {n}/{}", plan.focus_total())
            } else {
                "Focus".into()
            }
        }
    }
}

/// Minutes per day for the last seven days ending at `days.last()`.
pub fn week_minutes(hist: &BTreeMap<String, u32>, days: &[String]) -> Vec<u32> {
    days.iter().map(|d| hist.get(d).copied().unwrap_or(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;
    fn day_of(ms: i64) -> String {
        // test calendar: one "day" is 1000 minutes
        format!("d{}", ms / (1000 * MIN))
    }
    fn plan() -> Plan {
        Plan::from_options(25.0, 5.0, 0.0, 15.0, "", 0.0, false)
    }

    #[test]
    fn parse() {
        let p = parse_sequence("25 focus, 5 break, 25 focus, 15 long");
        assert_eq!(
            p.steps.unwrap().iter().map(|s| (s.kind, s.ms / MIN)).collect::<Vec<_>>(),
            vec![(Kind::Focus, 25), (Kind::Break, 5), (Kind::Focus, 25), (Kind::Long, 15)]
        );
        assert_eq!(parse_sequence("focus 50; short break 10").steps.unwrap().len(), 2);
        assert_eq!(parse_sequence("25 min long break").steps.unwrap()[0].kind, Kind::Long);
        assert_eq!(parse_sequence("25m f, 5 b").steps.unwrap()[1].kind, Kind::Break);
        let bad = parse_sequence("25 focus, banana");
        assert!(bad.steps.is_none());
        assert_eq!(bad.bad.as_deref(), Some("banana"));
        assert!(parse_sequence("0 focus").steps.is_none());
        assert!(parse_sequence("700 focus").steps.is_none());
        assert!(parse_sequence("").steps.is_none() && parse_sequence("").bad.is_none());
    }

    #[test]
    fn plans() {
        assert_eq!(plan().steps.len(), 2);
        let p = Plan::from_options(25.0, 5.0, 4.0, 15.0, "", 0.0, false);
        assert_eq!(p.steps.len(), 8);
        assert_eq!(p.steps[7].kind, Kind::Long);
        assert_eq!(p.steps[3].kind, Kind::Break);
        assert_ne!(p.sig(), plan().sig());
        let own = Plan::from_options(25.0, 5.0, 0.0, 15.0, "10 focus, 2 break", 3.0, true);
        assert_eq!(own.steps.len(), 2);
        assert_eq!(own.rounds, 3);
        assert!(own.sig().ends_with("/3/tap"));
        // out-of-range options are clamped, zero falls back to the default
        let c = Plan::from_options(0.0, 999.0, 0.0, 0.0, "", 0.0, false);
        assert_eq!(c.steps[0].ms, 25 * MIN);
        assert_eq!(c.steps[1].ms, 60 * MIN);
    }

    #[test]
    fn runs_through_steps_unattended() {
        let p = plan();
        let mut st = PomoState::fresh(&p, "d0");
        toggle(&mut st, 0);
        assert_eq!(st.ends_at, Some(25 * MIN));
        // 70 minutes later: focus(25) break(5) focus(25) break(5) -> 60 done, now in focus #3 at +10
        let r = replay(&p, &st, 70 * MIN, &day_of);
        assert_eq!(r.completed.len(), 2);
        assert_eq!(r.state.count, 2);
        assert_eq!(r.state.step, 0);
        assert_eq!(r.state.ends_at, Some(85 * MIN));
        assert_eq!(remaining(&r.state, 70 * MIN), 15 * MIN);
        assert_eq!(r.last_end, Some(60 * MIN));
        assert!(!r.finished);
    }

    #[test]
    fn pause_and_resume() {
        let p = plan();
        let mut st = PomoState::fresh(&p, "d0");
        toggle(&mut st, 0);
        toggle(&mut st, 10 * MIN);
        assert_eq!(st.ends_at, None);
        assert_eq!(st.left, 15 * MIN);
        // a paused timer never advances
        assert_eq!(replay(&p, &st, 999 * MIN, &day_of).completed.len(), 0);
        toggle(&mut st, 100 * MIN);
        assert_eq!(st.ends_at, Some(115 * MIN));
    }

    #[test]
    fn tap_to_start_waits() {
        let p = Plan::from_options(25.0, 5.0, 0.0, 15.0, "", 0.0, true);
        let mut st = PomoState::fresh(&p, "d0");
        toggle(&mut st, 0);
        let r = replay(&p, &st, 30 * MIN, &day_of);
        assert_eq!(r.state.step, 1);
        assert_eq!(r.state.ends_at, None);
        assert_eq!(r.state.left, 5 * MIN);
        assert_eq!(r.state.count, 1);
    }

    #[test]
    fn limited_rounds_stop() {
        let p = Plan::from_options(25.0, 5.0, 0.0, 15.0, "1 focus, 1 break", 2.0, false);
        let mut st = PomoState::fresh(&p, "d0");
        toggle(&mut st, 0);
        let r = replay(&p, &st, 100 * MIN, &day_of);
        assert!(r.finished);
        assert_eq!(r.state.ends_at, None);
        assert_eq!(r.state.count, 2);
        assert_eq!((r.state.step, r.state.round), (0, 0));
    }

    #[test]
    fn day_rollover_resets_count() {
        let p = Plan::from_options(25.0, 5.0, 0.0, 15.0, "", 0.0, false);
        let mut st = PomoState::fresh(&p, "d0");
        st.count = 3;
        st.ends_at = Some(999 * MIN + 1); // ends just after the "day" boundary at 1000? no: before
        st.ends_at = Some(1010 * MIN); // ends in d1
        let r = replay(&p, &st, 1015 * MIN, &day_of);
        assert_eq!(r.state.day, "d1");
        assert_eq!(r.state.count, 1);
        // an unattended step that ended before midnight counts for that day
        let mut hist = r.state.clone();
        add_history(&mut hist, &r.completed, &day_of);
        assert_eq!(hist.hist.get("d1"), Some(&25));
        // new day with no completions: counter shows zero
        let r2 = replay(&p, &PomoState { ends_at: None, ..st }, 2500 * MIN, &day_of);
        assert_eq!(r2.state.count, 0);
    }

    #[test]
    fn controls() {
        let p = plan();
        let mut st = PomoState::fresh(&p, "d0");
        skip(&p, &mut st);
        assert_eq!(st.step, 1);
        assert_eq!(st.count, 0);
        // reset on a pristine step goes back to the start
        reset(&p, &mut st);
        assert_eq!(st.step, 0);
        toggle(&mut st, 0);
        toggle(&mut st, 5 * MIN);
        reset(&p, &mut st);
        assert_eq!((st.step, st.left), (0, 25 * MIN));
        assert_eq!(step_label(&p, 0), "Focus");
        assert_eq!(step_label(&p, 1), "Break");
        let p4 = Plan::from_options(25.0, 5.0, 2.0, 15.0, "", 0.0, false);
        assert_eq!(step_label(&p4, 2), "Focus 2/2");
        assert_eq!(step_label(&p4, 3), "Long break");
    }

    #[test]
    fn history_keeps_a_week() {
        let p = plan();
        let mut st = PomoState::fresh(&p, "d0");
        for d in 0..10 {
            add_history(
                &mut st,
                &[Completion { end_ms: d * 1000 * MIN, minutes: 25 }],
                &day_of,
            );
        }
        assert_eq!(st.hist.len(), 7);
        assert!(!st.hist.contains_key("d0"));
        let days: Vec<String> = (3..10).map(|d| format!("d{d}")).collect();
        assert_eq!(week_minutes(&st.hist, &days), vec![25; 7]);
    }

    #[test]
    fn state_roundtrip() {
        let p = plan();
        let mut st = PomoState::fresh(&p, "d0");
        toggle(&mut st, 5);
        st.count = 2;
        st.hist.insert("d0".into(), 50);
        let back = PomoState::load(Some(&st.to_json()), &p, "d0");
        assert_eq!(back, st);
        // another sequence: restart, history survives
        let other = Plan::from_options(50.0, 10.0, 0.0, 15.0, "", 0.0, false);
        let s2 = PomoState::load(Some(&st.to_json()), &other, "d0");
        assert_eq!(s2.step, 0);
        assert_eq!(s2.ends_at, None);
        assert_eq!(s2.hist.get("d0"), Some(&50));
        assert_eq!(PomoState::load(None, &p, "d0").left, 25 * MIN);
    }
}
