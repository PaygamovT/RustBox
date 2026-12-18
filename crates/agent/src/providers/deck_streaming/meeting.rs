//! `meeting-controls` (shortcuts of the call app), `presentation` (slide show remote) and the shared
//! `meeting-timer`.
//!
//! Actions: `meeting.key {slot: mic|camera|share|hand|leave}`, `presentation.control {op: start|next|prev|end|blank}`,
//! `meetingtimer.toggle`, `meetingtimer.reset`. Feed `meetingtimer:<timer id>` (1 s):
//! `{timer_id, elapsed_ms, running}`.
//!
//! Safety: the shortcut is taken from the widget's *current* options (a request only names a slot),
//! the widget's `control` option must be on, presentation keys are fixed, windows are found by
//! process name (checked characters) and a timer id is limited to letters, digits, `-` and `_`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Map, Value};

use super::keys::{parse_combo, parse_processes, Combo, Desktop};
use crate::platform::{ActionHandler, Provider, ProviderCtx};

pub const SLOTS: &[&str] = &["mic", "camera", "share", "hand", "leave"];

fn opt_str<'a>(w: &'a Widget, k: &str) -> &'a str {
    w.options.get(k).and_then(Value::as_str).unwrap_or("")
}

fn control_on(w: &Widget) -> bool {
    w.options.get("control").and_then(Value::as_bool) == Some(true)
}

/// `(shortcut, default window)` of a slot for a meeting app preset.
pub fn preset(app: &str, slot: &str) -> Option<(&'static str, &'static str)> {
    Some(match (app, slot) {
        ("zoom", "mic") => ("alt+a", "Zoom"),
        ("zoom", "camera") => ("alt+v", "Zoom"),
        ("zoom", "share") => ("alt+shift+s", "Zoom"),
        ("zoom", "hand") => ("alt+y", "Zoom"),
        ("zoom", "leave") => ("alt+q", "Zoom"),
        ("teams", "mic") => ("ctrl+shift+m", "ms-teams,Teams"),
        ("teams", "camera") => ("ctrl+shift+o", "ms-teams,Teams"),
        ("teams", "share") => ("ctrl+shift+e", "ms-teams,Teams"),
        ("teams", "hand") => ("ctrl+shift+k", "ms-teams,Teams"),
        ("teams", "leave") => ("ctrl+shift+h", "ms-teams,Teams"),
        ("meet", "mic") => ("ctrl+d", ""),
        ("meet", "camera") => ("ctrl+e", ""),
        ("meet", "hand") => ("ctrl+alt+h", ""),
        _ => return None,
    })
}

/// Shortcut and window processes of a slot from the widget's options (`app`, `<slot>_keys`, `window`).
pub fn slot_keys(w: &Widget, slot: &str) -> Result<(Combo, Vec<String>)> {
    if !SLOTS.contains(&slot) {
        bail!("unknown meeting control");
    }
    let app = if opt_str(w, "app").is_empty() { "zoom" } else { opt_str(w, "app") };
    let (text, window) = if app == "custom" {
        (opt_str(w, &format!("{slot}_keys")).to_string(), "")
    } else {
        let (k, win) = preset(app, slot).ok_or_else(|| anyhow!("{app} has no shortcut for this button"))?;
        (k.to_string(), win)
    };
    let combo = parse_combo(&text, true)?;
    let window_text = if opt_str(w, "window").trim().is_empty() { window } else { opt_str(w, "window") };
    Ok((combo, parse_processes(window_text)?))
}

pub struct MeetingActions(pub Arc<dyn Desktop>);

impl ActionHandler for MeetingActions {
    fn actions(&self) -> &'static [&'static str] {
        &["meeting.key", "presentation.control"]
    }
    fn handle(&self, _ctx: &ProviderCtx, w: &Widget, action: &str, args: &Value) -> Result<Value> {
        if !control_on(w) {
            bail!("controlling the computer is turned off in the widget's settings");
        }
        let (combo, procs) = match (action, w.kind.as_str()) {
            ("meeting.key", "meeting-controls") => slot_keys(w, args["slot"].as_str().unwrap_or(""))?,
            ("presentation.control", "presentation") => presentation_keys(w, args["op"].as_str().unwrap_or(""))?,
            _ => bail!("this widget cannot do that"),
        };
        if !procs.is_empty() {
            self.0.focus(&procs)?;
        }
        self.0.press(&combo)?;
        Ok(Value::Null)
    }
}

/// Fixed keys of the slide show remote and the window to bring forward.
pub fn presentation_keys(w: &Widget, op: &str) -> Result<(Combo, Vec<String>)> {
    let key = match op {
        "start" => "f5",
        "next" => "right",
        "prev" => "left",
        "end" => "esc",
        "blank" => "b",
        _ => bail!("unknown presentation operation"),
    };
    let procs = match opt_str(w, "app") {
        "libreoffice" => vec!["soffice".to_string()],
        "current" => vec![],
        _ => vec!["POWERPNT".to_string()],
    };
    Ok((parse_combo(key, false)?, procs))
}

// ------------------------------------------------------------------ meeting timer

#[derive(Default)]
pub struct Timers {
    gate: Mutex<()>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn timer_id(w: &Widget) -> String {
    let id = opt_str(w, "timerId").trim();
    if id.is_empty() {
        "default".into()
    } else {
        id.to_string()
    }
}

fn load(ctx: &ProviderCtx) -> Map<String, Value> {
    std::fs::read_to_string(ctx.data_dir.join("meeting-timers.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn save(ctx: &ProviderCtx, m: &Map<String, Value>) -> Result<()> {
    let path = ctx.data_dir.join("meeting-timers.json");
    let tmp = ctx.data_dir.join("meeting-timers.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(m)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// `(elapsed_ms, running)` of one timer entry at `now`.
pub fn elapsed(entry: Option<&Value>, now: u64) -> (u64, bool) {
    let Some(e) = entry else { return (0, false) };
    let base = e["elapsed_ms"].as_u64().unwrap_or(0);
    match e["started_ms"].as_u64() {
        Some(s) => (base + now.saturating_sub(s), true),
        None => (base, false),
    }
}

pub struct TimerFeed(pub Arc<Timers>);

impl Provider for TimerFeed {
    fn name(&self) -> &'static str {
        "meetingtimer"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let id = param.filter(|p| !p.is_empty()).unwrap_or("default");
        if !valid_id(id) {
            bail!("the timer id may only use letters, digits, - and _");
        }
        let _g = self.0.gate.lock().unwrap();
        let (ms, running) = elapsed(load(ctx).get(id), ctx.clock.now_ms());
        Ok(json!({ "timer_id": id, "elapsed_ms": ms, "running": running }))
    }
}

pub struct TimerActions(pub Arc<Timers>);

impl ActionHandler for TimerActions {
    fn actions(&self) -> &'static [&'static str] {
        &["meetingtimer.toggle", "meetingtimer.reset"]
    }
    fn handle(&self, ctx: &ProviderCtx, w: &Widget, action: &str, _args: &Value) -> Result<Value> {
        if w.kind != "meeting-timer" {
            bail!("not a meeting timer");
        }
        let id = timer_id(w);
        if !valid_id(&id) {
            bail!("the timer id may only use letters, digits, - and _");
        }
        let _g = self.0.gate.lock().unwrap();
        let mut all = load(ctx);
        if all.len() >= 64 && !all.contains_key(&id) {
            bail!("too many timers");
        }
        let now = ctx.clock.now_ms();
        let (ms, running) = elapsed(all.get(&id), now);
        let next = if action == "meetingtimer.reset" {
            json!({ "elapsed_ms": 0, "started_ms": null })
        } else if running {
            json!({ "elapsed_ms": ms, "started_ms": null })
        } else {
            json!({ "elapsed_ms": ms, "started_ms": now })
        };
        all.insert(id, next);
        save(ctx, &all)?;
        Ok(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::super::keys::recorder::Recorder;
    use super::*;
    use crate::platform::{HttpClient, MemSecretStore, WidgetDataStore};
    use crate::server::ManualClock;

    fn ctx(dir: &std::path::Path, clock: Arc<ManualClock>) -> ProviderCtx {
        ProviderCtx {
            secrets: Arc::new(MemSecretStore::new()),
            data_dir: dir.to_path_buf(),
            widget_data: Arc::new(WidgetDataStore::open(dir.join("wd")).unwrap()),
            http: HttpClient::default(),
            clock,
        }
    }

    fn widget(kind: &str, o: Value) -> Widget {
        Widget { id: "w".into(), kind: kind.into(), x: 0, y: 0, w: 6, h: 4, options: o.as_object().unwrap().clone() }
    }

    #[test]
    fn meeting_keys_come_from_the_current_config() {
        let rec = Arc::new(Recorder::default());
        let h = MeetingActions(rec.clone());
        let d = tempfile::tempdir().unwrap();
        let c = ctx(d.path(), Arc::new(ManualClock::new(1)));
        let off = widget("meeting-controls", json!({ "app": "zoom" }));
        assert!(h.handle(&c, &off, "meeting.key", &json!({ "slot": "mic" })).is_err());
        let zoom = widget("meeting-controls", json!({ "app": "zoom", "control": true }));
        h.handle(&c, &zoom, "meeting.key", &json!({ "slot": "mic" })).unwrap();
        let teams = widget("meeting-controls", json!({ "app": "teams", "control": true, "window": "chrome" }));
        h.handle(&c, &teams, "meeting.key", &json!({ "slot": "leave" })).unwrap();
        let custom = widget("meeting-controls", json!({ "app": "custom", "control": true, "mic_keys": "ctrl+alt+m", "camera_keys": "m" }));
        h.handle(&c, &custom, "meeting.key", &json!({ "slot": "mic" })).unwrap();
        assert!(h.handle(&c, &custom, "meeting.key", &json!({ "slot": "camera" })).is_err(), "a bare letter is refused");
        assert!(h.handle(&c, &custom, "meeting.key", &json!({ "slot": "share" })).is_err(), "unassigned");
        assert!(h.handle(&c, &custom, "meeting.key", &json!({ "slot": "shutdown" })).is_err());
        let meet = widget("meeting-controls", json!({ "app": "meet", "control": true }));
        assert!(h.handle(&c, &meet, "meeting.key", &json!({ "slot": "share" })).is_err(), "no preset key");
        let other = widget("button", json!({ "control": true }));
        assert!(h.handle(&c, &other, "meeting.key", &json!({ "slot": "mic" })).is_err());
        assert_eq!(
            *rec.log.lock().unwrap(),
            ["focus:Zoom", "key:alt+a", "focus:chrome", "key:ctrl+shift+h", "key:ctrl+alt+m"]
        );
    }

    #[test]
    fn a_missing_window_stops_before_any_key() {
        let rec = Arc::new(Recorder { fail_focus: true, ..Default::default() });
        let h = MeetingActions(rec.clone());
        let d = tempfile::tempdir().unwrap();
        let c = ctx(d.path(), Arc::new(ManualClock::new(1)));
        let w = widget("meeting-controls", json!({ "app": "zoom", "control": true }));
        assert!(h.handle(&c, &w, "meeting.key", &json!({ "slot": "mic" })).is_err());
        assert!(rec.log.lock().unwrap().is_empty());
    }

    #[test]
    fn presentation_uses_fixed_keys() {
        let rec = Arc::new(Recorder::default());
        let h = MeetingActions(rec.clone());
        let d = tempfile::tempdir().unwrap();
        let c = ctx(d.path(), Arc::new(ManualClock::new(1)));
        let p = widget("presentation", json!({ "control": true }));
        let lo = widget("presentation", json!({ "control": true, "app": "libreoffice" }));
        let cur = widget("presentation", json!({ "control": true, "app": "current" }));
        for (w, op) in [(&p, "start"), (&p, "next"), (&lo, "prev"), (&cur, "blank"), (&cur, "end")] {
            h.handle(&c, w, "presentation.control", &json!({ "op": op })).unwrap();
        }
        assert!(h.handle(&c, &p, "presentation.control", &json!({ "op": "ctrl+alt+delete" })).is_err());
        assert!(h.handle(&c, &widget("presentation", json!({})), "presentation.control", &json!({ "op": "next" })).is_err());
        assert!(h.handle(&c, &p, "meeting.key", &json!({ "slot": "mic" })).is_err());
        assert_eq!(
            *rec.log.lock().unwrap(),
            ["focus:POWERPNT", "key:f5", "focus:POWERPNT", "key:right", "focus:soffice", "key:left", "key:b", "key:esc"]
        );
    }

    #[test]
    fn timer_persists_and_is_shared_by_id() {
        let d = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new(1_000));
        let c = ctx(d.path(), clock.clone());
        let t = Arc::new(Timers::default());
        let (feed, act) = (TimerFeed(t.clone()), TimerActions(t.clone()));
        let w = widget("meeting-timer", json!({ "timerId": "standup" }));
        let sample = |id: &str| feed.sample(&c, Some(id)).unwrap();
        assert_eq!(sample("standup")["elapsed_ms"], 0);
        act.handle(&c, &w, "meetingtimer.toggle", &Value::Null).unwrap();
        clock.set_ms(61_000);
        let v = sample("standup");
        assert_eq!((v["elapsed_ms"].clone(), v["running"].clone()), (json!(60_000), json!(true)));
        // another widget with the same id, and a new agent reading the same file
        let fresh = TimerFeed(Arc::new(Timers::default()));
        assert_eq!(fresh.sample(&c, Some("standup")).unwrap()["elapsed_ms"], 60_000);
        assert_eq!(sample("other")["elapsed_ms"], 0);
        act.handle(&c, &w, "meetingtimer.toggle", &Value::Null).unwrap();
        clock.set_ms(500_000);
        let v = sample("standup");
        assert_eq!((v["elapsed_ms"].clone(), v["running"].clone()), (json!(60_000), json!(false)));
        act.handle(&c, &w, "meetingtimer.toggle", &Value::Null).unwrap();
        act.handle(&c, &w, "meetingtimer.reset", &Value::Null).unwrap();
        let v = sample("standup");
        assert_eq!((v["elapsed_ms"].clone(), v["running"].clone()), (json!(0), json!(false)));
        let bad = widget("meeting-timer", json!({ "timerId": "../x" }));
        assert!(act.handle(&c, &bad, "meetingtimer.toggle", &Value::Null).is_err());
        assert!(feed.sample(&c, Some("a b")).is_err());
        assert!(act.handle(&c, &widget("clock", json!({})), "meetingtimer.reset", &Value::Null).is_err());
    }
}
