//! What each Control Deck widget shows: a list of cells (rectangle, text, state, action). Drawing
//! and tapping both use the same cells, so they can never disagree.

use serde_json::{json, Value};

use super::model::*;
use crate::core::layout::Rect;
use crate::widgets::WidgetView;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Idle,
    Running,
    Ok,
    Fail,
    Active,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Act {
    pub name: &'static str,
    pub args: Value,
    /// Destructive: needs a second tap on the same key.
    pub confirm_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub rect: Rect,
    pub icon: String,
    pub label: String,
    pub sub: String,
    pub tone: Tone,
    pub act: Option<Act>,
    /// Icon only (row buttons).
    pub small: bool,
    /// Colour chosen in the options (dev-servers); replaces the tone colour.
    pub colour: Option<crate::core::model::Rgb>,
    /// What the tile runs; used to guess a picture when `icon` is empty.
    pub hint: String,
    /// Give a tile without a known picture its first letter.
    pub letter: bool,
}

impl Cell {
    fn new(rect: Rect, icon: &str, label: &str) -> Cell {
        Cell { rect, icon: icon.into(), label: label.into(), sub: String::new(), tone: Tone::Idle, act: None, small: false, colour: None, hint: String::new(), letter: false }
    }
    fn act(mut self, name: &'static str, args: Value) -> Cell {
        self.act = Some(Act { name, args, confirm_key: None });
        self
    }
    fn confirm(mut self, key: String) -> Cell {
        if let Some(a) = self.act.as_mut() {
            a.confirm_key = Some(key);
        }
        self
    }
}

fn lines(w: &WidgetView, key: &str) -> Vec<String> {
    w.widget
        .options
        .get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn feed_data<'a>(w: &'a WidgetView, prefix: &str) -> Option<&'a Value> {
    w.feed_ids().iter().find(|i| i.as_str() == prefix || i.starts_with(&format!("{prefix}:"))).and_then(|i| w.feed(i)).filter(|f| f.ok).map(|f| &f.data)
}

fn hint(kind: &str) -> String {
    let example = match kind {
        "hotkeys" => "Copy | ctrl+c",
        "snippets" => "Mail |  | me@example.com",
        "workflow-runner" => "CI | owner/repo | ci.yml | main",
        "services" => "Spooler | Spooler",
        _ => "Name | what to run",
    };
    format!("Nothing to show yet: add lines like  {example}  in the widget settings")
}

fn default_cols(kind: &str) -> usize {
    match kind {
        "midi-pad" => 4,
        "snippets" | "project-launcher" | "display-profiles" | "window-layouts" => 2,
        _ => 3,
    }
}

/// Cells of the widget inside `r`, or a message to show instead.
pub fn build(w: &WidgetView, r: Rect) -> Result<Vec<Cell>, String> {
    let kind = w.widget.kind.as_str();
    if let Some(d) = feed_data(w, "deck-jobs") {
        if d.get("supported") == Some(&json!(false)) {
            return Err("The Control Deck needs the agent on Windows".into());
        }
    }
    match kind {
        "services" => services(w, r),
        "desktops" => desktops(w, r),
        "power-plans" => plans(w, r),
        "system-keys" => system_keys(w, r),
        "power-controls" => power(w, r),
        _ => items(w, r, kind),
    }
}

fn items(w: &WidgetView, r: Rect, kind: &str) -> Result<Vec<Cell>, String> {
    let list = parse_items(kind, &lines(w, "items"));
    if list.is_empty() {
        return Err(hint(kind));
    }
    let jobs = feed_data(w, "deck-jobs");
    let id = w.widget.id.as_str();
    let n = list.len();
    let list_layout = matches!(kind, "task-runner" | "workflow-runner") || (kind == "dev-servers" && w.opt_str("layout") == Some("list"));
    let rects = if list_layout {
        rows(r, n, 44.0)
    } else {
        let cols = if kind == "dev-servers" { 2 } else { w.opt_f64("columns", default_cols(kind) as f64) as usize };
        grid(r, n, cols)
    };
    let mut out = Vec::new();
    for (i, (e, rect)) in list.iter().zip(rects).enumerate() {
        let mut c = Cell::new(rect, &icon_of(kind, e), &e.label);
        c.hint = match kind {
            "hotkeys" => "keyboard".into(),
            "snippets" => "text".into(),
            "script-pad" => "terminal".into(),
            "window-layouts" => "layout".into(),
            "display-profiles" => "screen".into(),
            "project-launcher" => "code".into(),
            "midi-pad" => "music".into(),
            "osc-pad" => "sliders".into(),
            _ => e.part(0).to_string(),
        };
        c.letter = true;
        let jv = jobs.and_then(|d| job(d, id, i));
        if let Some(j) = &jv {
            c.tone = match j.state {
                JobState::Running => Tone::Running,
                JobState::Ok => Tone::Ok,
                JobState::Fail => Tone::Fail,
                JobState::Stopped => Tone::Idle,
            };
        }
        let args = json!({ "index": i });
        match kind {
            "task-runner" | "workflow-runner" | "script-pad" | "macro-pad" | "window-layouts" => {
                let ok = if kind == "workflow-runner" { "started" } else if kind == "task-runner" { "passed" } else { "done" };
                if let Some(j) = &jv {
                    c.sub = job_text(j, ok);
                    if j.state == JobState::Fail && !j.tail.is_empty() {
                        c.sub = format!("{} - {}", c.sub, j.tail.lines().last().unwrap_or(""));
                    }
                }
                c = c.act("deck.run", args);
                if kind == "workflow-runner" {
                    c = c.confirm(format!("wf:{i}"));
                    c.icon = "🐙".into();
                } else if kind == "task-runner" {
                    c.hint = "wrench".into();
                }
            }
            "dev-servers" => {
                let running = jv.as_ref().is_some_and(|j| j.state == JobState::Running);
                c.sub = if running { "running - tap to stop".into() } else { jv.as_ref().map(|j| job_text(j, "")).unwrap_or_else(|| "stopped".into()) };
                c.tone = if running { Tone::Running } else { Tone::Idle };
                if w.opt_bool("customColors", false) && !list_layout {
                    let (key, def) = if running { ("runningColor", "#34d399") } else { ("stoppedColor", "#94a3b8") };
                    c.colour = crate::core::model::parse_hex_color(w.opt_str(key).unwrap_or(def));
                }
                c.icon = "💻".into();
                c = if running { c.act("deck.stop", args).confirm(format!("stop:{i}")) } else { c.act("deck.run", args) };
            }
            _ => c = c.act("deck.run", args),
        }
        if kind == "snippets" && !w.opt_bool("hideText", true) {
            c.sub = e.part(1).chars().take(24).collect();
        }
        out.push(c);
    }
    Ok(out)
}

fn services(w: &WidgetView, r: Rect) -> Result<Vec<Cell>, String> {
    let list = parse_items("services", &lines(w, "items"));
    if list.is_empty() {
        return Err(hint("services"));
    }
    let states = feed_data(w, "deck-services").filter(|d| d.get("supported") != Some(&json!(false)));
    if feed_data(w, "deck-services").is_some() && states.is_none() {
        return Err("Services need the agent on Windows".into());
    }
    let allow = w.opt_bool("allowStop", false);
    let jobs = feed_data(w, "deck-jobs");
    let mut out = Vec::new();
    for (i, (e, rect)) in list.iter().zip(rows(r, list.len(), 44.0)).enumerate() {
        let name = e.part(0);
        let state = states
            .and_then(|d| d.get("services")?.as_array())
            .and_then(|a| a.iter().find(|s| s.get("name").and_then(Value::as_str) == Some(name)))
            .and_then(|s| s.get("state")?.as_str())
            .unwrap_or("...");
        let busy = jobs.and_then(|d| job(d, &w.widget.id, i)).is_some_and(|j| j.state == JobState::Running);
        let btn = if allow { 3.0 } else { 1.0 };
        let bw = (rect.h * 1.1).min(52.0).min(rect.w * 0.55 / btn - 4.0).max(18.0);
        let main = Rect::new(rect.x, rect.y, rect.w - btn * (bw + 4.0), rect.h);
        let mut c = Cell::new(main, "⚙", &e.label);
        c.sub = if busy { "restarting...".into() } else { state.to_string() };
        c.tone = match state {
            "running" => Tone::Ok,
            "starting" | "stopping" => Tone::Running,
            "stopped" | "missing" => Tone::Idle,
            _ => Tone::Idle,
        };
        out.push(c);
        let mut x = main.right() + 4.0;
        let mut button = |icon: &str, op: &'static str, confirm: bool| {
            let mut b = Cell::new(Rect::new(x, rect.y, bw, rect.h), icon, "").act("deck.service", json!({ "index": i, "op": op }));
            if confirm {
                b = b.confirm(format!("svc:{i}:{op}"));
            }
            b.small = true;
            x += bw + 4.0;
            out.push(b);
        };
        button("▶", "start", false);
        if allow {
            button("■", "stop", true);
            button("↻", "restart", true);
        }
    }
    Ok(out)
}

fn desktops(w: &WidgetView, r: Rect) -> Result<Vec<Cell>, String> {
    let count = w.opt_f64("count", 4.0).clamp(2.0, 9.0) as usize;
    let cur = feed_data(w, "deck-desktops").and_then(|d| d.get("current")?.as_u64()).map(|c| c as usize);
    let bar = Rect::new(r.x, r.y, r.w, r.h.min(110.0));
    let mut out = grid(bar, count, count)
        .into_iter()
        .enumerate()
        .map(|(i, rect)| {
            let mut c = Cell::new(rect, "", &(i + 1).to_string()).act("deck.desktop", json!({ "op": "goto", "index": i }));
            if cur == Some(i) {
                c.tone = Tone::Active;
            }
            c
        })
        .collect::<Vec<_>>();
    let arrows_y = bar.bottom() + 6.0;
    if arrows_y + 28.0 <= r.bottom() {
        let h = (r.bottom() - arrows_y).min(60.0);
        let half = (r.w - 6.0) / 2.0;
        out.push(Cell::new(Rect::new(r.x, arrows_y, half, h), "◀", "Previous").act("deck.desktop", json!({ "op": "prev" })));
        out.push(Cell::new(Rect::new(r.x + half + 6.0, arrows_y, half, h), "▶", "Next").act("deck.desktop", json!({ "op": "next" })));
    }
    Ok(out)
}

fn plans(w: &WidgetView, r: Rect) -> Result<Vec<Cell>, String> {
    let Some(d) = feed_data(w, "deck-plans") else {
        return Err("Waiting for the computer...".into());
    };
    if d.get("supported") == Some(&json!(false)) {
        return Err("Power plans need the agent on Windows".into());
    }
    let only: Vec<String> = lines(w, "plans").iter().map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()).collect();
    let list: Vec<&Value> = d
        .get("plans")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter(|p| only.is_empty() || only.contains(&p["name"].as_str().unwrap_or("").to_lowercase())).collect())
        .unwrap_or_default();
    if list.is_empty() {
        return Err("No power plans found".into());
    }
    Ok(list
        .iter()
        .zip(rows(r, list.len(), 44.0))
        .map(|(p, rect)| {
            let active = p["active"].as_bool().unwrap_or(false);
            let mut c = Cell::new(rect, if active { "✔" } else { "⚡" }, p["name"].as_str().unwrap_or("?")).act("deck.plan", json!({ "guid": p["guid"] }));
            if active {
                c.tone = Tone::Active;
                c.sub = "active".into();
            }
            c
        })
        .collect())
}

fn system_keys(w: &WidgetView, r: Rect) -> Result<Vec<Cell>, String> {
    let mut defs = Vec::new();
    if w.opt_bool("showLock", true) {
        defs.push(("🔒", "Lock", "lock"));
    }
    if w.opt_bool("showDisplayOff", true) {
        defs.push(("🖥", "Displays off", "display-off"));
    }
    if defs.is_empty() {
        return Err("Turn a button on in the widget settings".into());
    }
    let cols = if r.w >= r.h { defs.len() } else { 1 };
    Ok(defs.iter().zip(grid(r, defs.len(), cols)).map(|((i, l, op), rect)| Cell::new(rect, i, l).act("deck.system", json!({ "op": op }))).collect())
}

fn power(w: &WidgetView, r: Rect) -> Result<Vec<Cell>, String> {
    // Wake-on-LAN lines: `label | MAC | broadcast`; the agent re-reads them, the phone sends the index
    let wake: Vec<String> = lines(w, "wol").iter().filter(|l| l.split('|').nth(1).is_some_and(|m| !m.trim().is_empty())).map(|l| l.split('|').next().unwrap_or("").trim().to_string()).collect();
    let enabled = w.opt_bool("enabled", false);
    if !enabled && wake.is_empty() {
        return Err("Power actions are off. Allow them in the widget settings".into());
    }
    let mut defs: Vec<(String, String, String)> = Vec::new();
    for (flag, default, icon, label, op) in [
        ("showSleep", true, "🌙", "Sleep", "sleep"),
        ("showHibernate", false, "❄", "Hibernate", "hibernate"),
        ("showRestart", true, "↻", "Restart", "restart"),
        ("showShutdown", true, "⏻", "Shut down", "shutdown"),
    ] {
        if enabled && w.opt_bool(flag, default) {
            defs.push((icon.into(), label.into(), op.into()));
        }
    }
    if enabled && defs.is_empty() && wake.is_empty() {
        return Err("Turn a button on in the widget settings".into());
    }
    if enabled && !defs.is_empty() {
        defs.push(("✖".into(), "Cancel".into(), "abort".into()));
    }
    for (i, name) in wake.iter().enumerate() {
        defs.push(("⚡".into(), format!("Wake {name}"), format!("wol:{i}")));
    }
    let per = r.w / defs.len() as f32;
    let cols = if per >= 76.0 { defs.len() } else if r.w >= 220.0 { 3 } else { 2 };
    Ok(defs
        .iter()
        .zip(grid(r, defs.len(), cols))
        .map(|((i, l, op), rect)| {
            if let Some(n) = op.strip_prefix("wol:").and_then(|n| n.parse::<usize>().ok()) {
                return Cell::new(rect, i, l).act("deck.wol", json!({ "index": n }));
            }
            let c = Cell::new(rect, i, l).act("deck.power", json!({ "op": op }));
            if op == "abort" {
                c
            } else {
                c.confirm(format!("power:{op}"))
            }
        })
        .collect())
}
