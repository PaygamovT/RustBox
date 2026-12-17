//! A small rules engine (feed `rules:<rules text>`, action `rules.pause`).
//!
//! One rule per line: `name | condition | action`. A condition is one or more comparisons joined
//! with `and`, optionally followed by `for <seconds>`:
//!
//! * signals: `mic`, `camera` (true/false), `cpu`, `ram` (percent), `time` (`HH:MM`, local),
//!   `push.<key>` (true/false);
//! * operators: `==  !=  >  <  >=  <=`.
//!
//! Actions are a fixed whitelist (nothing else can be named): `push <key> on|off` (a value other
//! widgets read, undone when the condition ends) and `notify <text>` (an entry in the rules list).
//! The rules come from the widget's options in the current config (they are the feed parameter),
//! so editing a rule replaces it at once. Evaluation runs while the widget is on a page and a
//! phone or the editor is connected.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};
use sysinfo::System;

use super::onair;
use crate::platform::{ActionHandler, Provider, ProviderCtx};

pub const MAX_RULES: usize = 12;
const RELEASE_MS: u64 = 4000;
const NOTIFY_COOLDOWN_MS: u64 = 60_000;
const MAX_EVENTS: usize = 20;

#[derive(Debug, Clone, PartialEq)]
pub enum Signal {
    Mic,
    Camera,
    Cpu,
    Ram,
    Time,
    Push(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    Eq,
    Ne,
    Gt,
    Lt,
    Ge,
    Le,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cond {
    pub signal: Signal,
    pub op: Op,
    pub rhs: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Push { key: String, on: bool },
    Notify(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub name: String,
    pub conds: Vec<Cond>,
    pub hold_s: u32,
    pub action: Action,
}

fn parse_cond(s: &str) -> Result<Cond> {
    let ops = [(">=", Op::Ge), ("<=", Op::Le), ("==", Op::Eq), ("!=", Op::Ne), (">", Op::Gt), ("<", Op::Lt)];
    let Some((i, tok, op)) = ops.iter().filter_map(|(t, o)| s.find(t).map(|i| (i, *t, *o))).min_by_key(|(i, ..)| *i) else {
        bail!("a condition needs one of == != > < >= <=");
    };
    let (l, r) = (s[..i].trim(), s[i + tok.len()..].trim());
    let signal = match l {
        "mic" => Signal::Mic,
        "camera" => Signal::Camera,
        "cpu" => Signal::Cpu,
        "ram" => Signal::Ram,
        "time" => Signal::Time,
        p if p.starts_with("push.") && onair::valid_key(&p[5..]) => Signal::Push(p[5..].to_string()),
        _ => bail!("unknown signal '{l}'"),
    };
    let rhs = match signal {
        Signal::Mic | Signal::Camera | Signal::Push(_) => match r {
            "true" | "on" => 1.0,
            "false" | "off" => 0.0,
            _ => bail!("'{l}' is compared with true or false"),
        },
        Signal::Time => {
            let (h, m) = r.split_once(':').ok_or_else(|| anyhow::anyhow!("time looks like 22:30"))?;
            let (h, m): (u32, u32) = (h.trim().parse()?, m.trim().parse()?);
            if h > 23 || m > 59 {
                bail!("time looks like 22:30");
            }
            f64::from(h * 60 + m)
        }
        _ => r.parse::<f64>().map_err(|_| anyhow::anyhow!("'{r}' is not a number"))?,
    };
    if matches!(signal, Signal::Mic | Signal::Camera | Signal::Push(_)) && !matches!(op, Op::Eq | Op::Ne) {
        bail!("'{l}' only supports == and !=");
    }
    Ok(Cond { signal, op, rhs })
}

/// Parse the condition part: comparisons joined by `and`, then an optional trailing `for N`.
fn parse_when(s: &str) -> Result<(Vec<Cond>, u32)> {
    let mut s = s.trim().to_string();
    let mut hold = 0u32;
    if let Some(i) = s.rfind(" for ") {
        if let Ok(n) = s[i + 5..].trim().parse::<u32>() {
            hold = n.min(3600);
            s.truncate(i);
        }
    }
    let lower = s.to_lowercase();
    let mut conds = Vec::new();
    let mut from = 0;
    let mut parts = Vec::new();
    while let Some(i) = lower[from..].find(" and ") {
        parts.push(&s[from..from + i]);
        from += i + 5;
    }
    parts.push(&s[from..]);
    for p in parts {
        conds.push(parse_cond(p)?);
    }
    if conds.len() > 4 {
        bail!("at most 4 conditions per rule");
    }
    Ok((conds, hold))
}

fn parse_action(s: &str) -> Result<Action> {
    let s = s.trim();
    let (verb, rest) = s.split_once(' ').unwrap_or((s, ""));
    match verb {
        "push" => {
            let mut it = rest.split_whitespace();
            let (Some(key), Some(v), None) = (it.next(), it.next(), it.next()) else {
                bail!("push <key> on|off");
            };
            if !onair::valid_key(key) {
                bail!("bad push key");
            }
            match v {
                "on" | "off" => Ok(Action::Push { key: key.into(), on: v == "on" }),
                _ => bail!("push <key> on|off"),
            }
        }
        "notify" => {
            let t: String = rest.chars().filter(|c| !c.is_control()).take(120).collect();
            if t.trim().is_empty() {
                bail!("notify needs a text");
            }
            Ok(Action::Notify(t.trim().to_string()))
        }
        _ => bail!("unknown action '{verb}' (allowed: push, notify)"),
    }
}

/// Parse the rules text: `(line index, rule or error)` for every non-empty, non-comment line.
pub fn parse_rules(text: &str) -> Vec<(String, Result<Rule, String>)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .take(MAX_RULES)
        .map(|l| {
            let parts: Vec<&str> = l.splitn(3, '|').map(str::trim).collect();
            let name: String = parts.first().copied().unwrap_or("").chars().take(40).collect();
            let r = (|| {
                if parts.len() != 3 || name.is_empty() {
                    bail!("expected: name | condition | action");
                }
                let (conds, hold_s) = parse_when(parts[1])?;
                Ok(Rule { name: name.clone(), conds, hold_s, action: parse_action(parts[2])? })
            })()
            .map_err(|e: anyhow::Error| e.to_string());
            (l.to_string(), r)
        })
        .collect()
}

#[derive(Debug, Clone, Default)]
pub struct Signals {
    pub mic: Option<bool>,
    pub camera: Option<bool>,
    pub cpu: Option<f64>,
    pub ram: Option<f64>,
    pub minutes: f64,
    pub push: HashMap<String, bool>,
}

fn holds(c: &Cond, s: &Signals) -> Option<bool> {
    let b = |v: Option<bool>| v.map(|v| if v { 1.0 } else { 0.0 });
    let lhs = match &c.signal {
        Signal::Mic => b(s.mic)?,
        Signal::Camera => b(s.camera)?,
        Signal::Cpu => s.cpu?,
        Signal::Ram => s.ram?,
        Signal::Time => s.minutes,
        Signal::Push(k) => b(Some(*s.push.get(k).unwrap_or(&false)))?,
    };
    Some(match c.op {
        Op::Eq => (lhs - c.rhs).abs() < 1e-9,
        Op::Ne => (lhs - c.rhs).abs() >= 1e-9,
        Op::Gt => lhs > c.rhs,
        Op::Lt => lhs < c.rhs,
        Op::Ge => lhs >= c.rhs,
        Op::Le => lhs <= c.rhs,
    })
}

/// Every condition holds (a signal that is unavailable counts as not holding).
pub fn rule_holds(r: &Rule, s: &Signals) -> bool {
    r.conds.iter().all(|c| holds(c, s) == Some(true))
}

#[derive(Debug, Default, Clone)]
struct RuleState {
    true_since: Option<u64>,
    false_since: Option<u64>,
    active: bool,
    last_notify: u64,
}

/// What a step did, for the caller to apply (push values) and show (events).
#[derive(Debug, Default, PartialEq)]
pub struct Effects {
    pub push: Vec<(String, bool)>,
    pub notify: Vec<String>,
}

/// Advance one rule's state at `now` ms; `paused` forces it inactive.
fn step(r: &Rule, st: &mut RuleState, holds_now: bool, paused: bool, now: u64, fx: &mut Effects) {
    let holds_now = holds_now && !paused;
    if holds_now {
        st.false_since = None;
        let since = *st.true_since.get_or_insert(now);
        if !st.active && now - since >= u64::from(r.hold_s) * 1000 {
            st.active = true;
            match &r.action {
                Action::Push { key, on } => fx.push.push((key.clone(), *on)),
                Action::Notify(t) => {
                    if st.last_notify == 0 || now - st.last_notify >= NOTIFY_COOLDOWN_MS {
                        st.last_notify = now;
                        fx.notify.push(t.clone());
                    }
                }
            }
        }
    } else {
        st.true_since = None;
        let since = *st.false_since.get_or_insert(now);
        if st.active && (paused || now - since >= RELEASE_MS) {
            st.active = false;
            if let Action::Push { key, on } = &r.action {
                fx.push.push((key.clone(), !*on)); // "while active": undo
            }
        }
    }
}

#[derive(Default)]
struct Engine {
    states: Vec<RuleState>,
    events: Vec<Value>,
}

static PAUSED_UNTIL: AtomicU64 = AtomicU64::new(0);

pub struct RulesFeed {
    engines: Mutex<HashMap<String, Engine>>,
    sys: Mutex<Option<System>>,
}

impl RulesFeed {
    pub fn new() -> Self {
        let mut sys = System::new().ok();
        if let Some(s) = sys.as_mut() {
            s.refresh_cpu_all(); // baseline for the first usage reading
        }
        RulesFeed { engines: Mutex::default(), sys: Mutex::new(sys) }
    }

    fn read_signals(&self, rules: &[Rule]) -> Signals {
        let uses = |f: &dyn Fn(&Signal) -> bool| rules.iter().any(|r| r.conds.iter().any(|c| f(&c.signal)));
        let mut s = Signals::default();
        if uses(&|x| *x == Signal::Mic) {
            let d = onair::mic();
            s.mic = d.supported.then_some(d.active);
        }
        if uses(&|x| *x == Signal::Camera) {
            let d = onair::camera();
            s.camera = d.supported.then_some(d.active);
        }
        if uses(&|x| matches!(x, Signal::Cpu | Signal::Ram)) {
            if let Some(sys) = self.sys.lock().unwrap().as_mut() {
                sys.refresh_cpu_usage();
                sys.refresh_memory();
                let n = sys.cpus().len();
                if n > 0 {
                    s.cpu = Some(sys.cpus().iter().map(|c| f64::from(c.usage())).sum::<f64>() / n as f64);
                }
                if sys.total_memory() > 0 {
                    s.ram = Some(sys.used_memory() as f64 * 100.0 / sys.total_memory() as f64);
                }
            }
        }
        {
            use chrono::Timelike;
            let n = chrono::Local::now();
            s.minutes = f64::from(n.hour() * 60 + n.minute());
        }
        for r in rules {
            for c in &r.conds {
                if let Signal::Push(k) = &c.signal {
                    s.push.insert(k.clone(), onair::push_get(k));
                }
            }
        }
        s
    }

    /// One evaluation round (the clock and the signals are parameters so tests can drive it).
    fn evaluate(&self, param: &str, now: u64, signals: Option<&Signals>) -> Value {
        let parsed = parse_rules(param);
        let rules: Vec<Rule> = parsed.iter().filter_map(|(_, r)| r.as_ref().ok().cloned()).collect();
        let sig = signals.cloned().unwrap_or_else(|| self.read_signals(&rules));
        let paused_until = PAUSED_UNTIL.load(Ordering::SeqCst);
        let paused = paused_until > now;
        let mut engines = self.engines.lock().unwrap();
        let eng = engines.entry(param.to_string()).or_default();
        eng.states.resize(rules.len(), RuleState::default());
        let mut fx = Effects::default();
        for (r, st) in rules.iter().zip(eng.states.iter_mut()) {
            step(r, st, rule_holds(r, &sig), paused, now, &mut fx);
        }
        for (k, on) in &fx.push {
            onair::push_set(k, *on);
        }
        for t in fx.notify {
            eng.events.insert(0, json!({ "t": now, "text": t }));
        }
        eng.events.truncate(MAX_EVENTS);
        let mut ri = 0;
        let list: Vec<Value> = parsed
            .iter()
            .map(|(line, r)| match r {
                Ok(rule) => {
                    let active = eng.states[ri].active;
                    ri += 1;
                    json!({ "name": rule.name, "text": line, "active": active, "error": null })
                }
                Err(e) => json!({ "name": line.split('|').next().unwrap_or("").trim(), "text": line, "active": false, "error": e }),
            })
            .collect();
        json!({ "rules": list, "events": eng.events, "paused_until": if paused { json!(paused_until) } else { Value::Null } })
    }
}

impl Default for RulesFeed {
    fn default() -> Self {
        Self::new()
    }
}

impl Provider for RulesFeed {
    fn name(&self) -> &'static str {
        "rules"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(2)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        Ok(self.evaluate(param.unwrap_or(""), ctx.clock.now_ms(), None))
    }
}

pub struct PauseAction;

impl ActionHandler for PauseAction {
    fn actions(&self) -> &'static [&'static str] {
        &["rules.pause"]
    }
    fn handle(&self, ctx: &ProviderCtx, w: &Widget, _a: &str, args: &Value) -> Result<Value> {
        if w.kind != "rules" {
            bail!("not a rules widget");
        }
        let minutes = args["minutes"].as_u64().unwrap_or(60).min(24 * 60);
        PAUSED_UNTIL.store(if minutes == 0 { 0 } else { ctx.clock.now_ms() + minutes * 60_000 }, Ordering::SeqCst);
        Ok(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(line: &str) -> Rule {
        parse_rules(line).remove(0).1.unwrap()
    }

    #[test]
    fn parses_rules_and_reports_errors_per_line() {
        let r = one("On a call | mic == true and camera == true for 5 | push onair on");
        assert_eq!(r.conds.len(), 2);
        assert_eq!(r.hold_s, 5);
        assert_eq!(r.action, Action::Push { key: "onair".into(), on: true });
        let rules = parse_rules("# comment\n\nA | cpu > 90 | notify hot\nB | cpu >> 9 | notify x\nC | mic == true | rm -rf /\nD | disk > 1 | notify x\nE | time >= 25:00 | notify x\nonly two | parts");
        let errs: Vec<bool> = rules.iter().map(|(_, r)| r.is_err()).collect();
        assert_eq!(errs, [false, true, true, true, true, true]);
        assert!(rules[2].1.as_ref().unwrap_err().contains("unknown action"));
        let r = one("Night | time >= 22:30 and time < 23:00 | notify late");
        assert_eq!(r.conds[0].rhs, 22.0 * 60.0 + 30.0);
        assert!(parse_rules("x | mic > true | notify a")[0].1.is_err());
    }

    #[test]
    fn actions_outside_the_whitelist_never_parse() {
        for bad in ["run calc.exe", "shell dir", "push", "push a b c", "push bad!key on", "notify", "keys ctrl+c", "page home"] {
            assert!(parse_action(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rule_count_and_text_are_capped() {
        let many = (0..40).map(|i| format!("r{i} | cpu > 1 | notify x")).collect::<Vec<_>>().join("\n");
        assert_eq!(parse_rules(&many).len(), MAX_RULES);
        let long = format!("n | cpu > 1 | notify {}", "x".repeat(500));
        assert!(matches!(&one(&long).action, Action::Notify(t) if t.len() == 120));
    }

    #[test]
    fn hold_release_and_undo() {
        let r = one("R | cpu > 50 for 3 | push t_hold on");
        let mut st = RuleState::default();
        let mut fx = Effects::default();
        step(&r, &mut st, true, false, 1000, &mut fx);
        step(&r, &mut st, true, false, 3000, &mut fx);
        assert!(!st.active && fx.push.is_empty(), "not held long enough");
        step(&r, &mut st, true, false, 4000, &mut fx);
        assert!(st.active);
        assert_eq!(fx.push, [("t_hold".into(), true)]);
        // a short dip does not release
        fx = Effects::default();
        step(&r, &mut st, false, false, 5000, &mut fx);
        step(&r, &mut st, false, false, 8000, &mut fx);
        assert!(st.active && fx.push.is_empty());
        step(&r, &mut st, false, false, 9100, &mut fx);
        assert!(!st.active);
        assert_eq!(fx.push, [("t_hold".into(), false)]);
    }

    #[test]
    fn notify_has_a_cooldown() {
        let r = one("N | cpu > 1 | notify hi");
        let mut st = RuleState::default();
        let mut fx = Effects::default();
        step(&r, &mut st, true, false, 1000, &mut fx);
        step(&r, &mut st, false, false, 2000, &mut fx);
        step(&r, &mut st, false, false, 7000, &mut fx);
        step(&r, &mut st, true, false, 8000, &mut fx); // active again within 60 s: silent
        assert_eq!(fx.notify.len(), 1);
    }

    #[test]
    fn engine_switches_the_push_store_and_pause_undoes_it() {
        let feed = RulesFeed::new();
        let text = "Mic live | mic == true | push eng_test on";
        let s = Signals { mic: Some(true), ..Signals::default() };
        let out = feed.evaluate(text, 10_000, Some(&s));
        assert_eq!(out["rules"][0]["active"], true);
        assert!(onair::push_get("eng_test"));
        // pausing ends the rule at once and undoes the value
        PAUSED_UNTIL.store(1_000_000, Ordering::SeqCst);
        let out = feed.evaluate(text, 11_000, Some(&s));
        PAUSED_UNTIL.store(0, Ordering::SeqCst);
        assert_eq!(out["rules"][0]["active"], false);
        assert_eq!(out["paused_until"], 1_000_000);
        assert!(!onair::push_get("eng_test"));
    }

    #[test]
    fn unavailable_signals_never_hold() {
        let r = one("R | mic == false | notify x");
        assert!(!rule_holds(&r, &Signals::default()));
        assert!(rule_holds(&r, &Signals { mic: Some(false), ..Signals::default() }));
    }
}
