//! Group "deck-control" (Control Deck): app-dock, hotkeys, macro-pad, snippets, script-pad,
//! task-runner, dev-servers, project-launcher, display-profiles, window-layouts, midi-pad,
//! osc-pad, workflow-runner, services, desktops, power-plans, system-keys, power-controls.
//!
//! Feeds (Windows only; elsewhere `{"supported": false}`):
//!
//! | feed | interval | data |
//! |---|---|---|
//! | `deck-jobs` | 1 s | `{supported, jobs: {"<widget>:<index>": {state: running\|ok\|fail\|stopped, code, since_ms, tail}}}` |
//! | `deck-services:<label \| name,...>` | 3 s | `{supported, services: [{name, state}]}` (`sc query`) |
//! | `deck-plans` | 5 s | `{supported, plans: [{guid, name, active}]}` (`powercfg /list`) |
//! | `deck-desktops` | 2 s | `{supported, current, total}` (registry; absent when unknown) |
//!
//! Actions (every handler re-reads the widget from the current config; the phone sends an index
//! into that widget's own list, never command text): `deck.run {index, confirm?}`,
//! `deck.stop {index, confirm?}` (dev-servers), `deck.service {index, op, confirm?}`,
//! `deck.plan {guid}`, `deck.desktop {op, index?}`, `deck.system {op}`, `deck.power {op, confirm?}`.
//!
//! Safety, in one place ([`Deck`]): only configured lines run; destructive operations (power,
//! service stop/restart, dev-server stop, workflow dispatch) need two calls, the first one only
//! arms for 8 s; rate limits (per second for input, 1 per 15 s for power); timeouts and output
//! caps on everything that runs; MIDI only to the configured device and OSC only to the
//! configured host and port. Tests use [`sys::Sys`] fakes: nothing in them touches the PC.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};

#[path = "deck_control/items.rs"]
mod items;
#[path = "deck_control/sys.rs"]
mod sys;

use items::*;
use sys::{RealSys, Server, Sys};

const ARM_MS: u64 = 8000;
const POWER_GAP_MS: u64 = 15_000;
const TAIL_CHARS: usize = 300;
const OUT_BYTES: usize = 4096;

fn opt_lines(w: &Widget, key: &str) -> Vec<String> {
    w.options
        .get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}
fn opt_str<'a>(w: &'a Widget, key: &str) -> &'a str {
    w.options.get(key).and_then(Value::as_str).unwrap_or("").trim()
}
fn opt_bool(w: &Widget, key: &str, default: bool) -> bool {
    w.options.get(key).and_then(Value::as_bool).unwrap_or(default)
}
fn opt_u64(w: &Widget, key: &str, default: u64, lo: u64, hi: u64) -> u64 {
    w.options.get(key).and_then(Value::as_f64).map(|v| v as u64).unwrap_or(default).clamp(lo, hi)
}

#[derive(Debug, Clone)]
struct Job {
    state: &'static str,
    code: Option<i32>,
    at_ms: u64,
    tail: String,
}

fn tail_of(s: &str) -> String {
    let s = s.trim();
    let n = s.chars().count();
    s.chars().skip(n.saturating_sub(TAIL_CHARS)).collect()
}

/// All state of the group: jobs, servers, armed confirmations and rate limits.
pub struct Deck {
    sys: Arc<dyn Sys>,
    jobs: Mutex<HashMap<String, Job>>,
    servers: Mutex<HashMap<String, Box<dyn Server>>>,
    armed: Mutex<HashMap<String, u64>>,
    hits: Mutex<Vec<u64>>,
    last_power: Mutex<Option<u64>>,
    /// Tests run background work inline.
    inline: bool,
}

impl Deck {
    pub fn new(sys: Arc<dyn Sys>, inline: bool) -> Arc<Deck> {
        Arc::new(Deck {
            sys,
            jobs: Mutex::default(),
            servers: Mutex::default(),
            armed: Mutex::default(),
            hits: Mutex::default(),
            last_power: Mutex::default(),
            inline,
        })
    }

    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// At most 10 deck actions in any 5 s.
    fn rate(&self, now: u64) -> Result<()> {
        let mut h = Self::lock(&self.hits);
        h.retain(|t| now.saturating_sub(*t) < 5000);
        if h.len() >= 10 {
            bail!("too many deck actions, slow down");
        }
        h.push(now);
        Ok(())
    }

    /// Two-step confirmation: `Ok(true)` when this call may proceed, `Ok(false)` when it only armed.
    fn confirm(&self, key: &str, confirm: bool, now: u64) -> Result<bool> {
        let mut a = Self::lock(&self.armed);
        a.retain(|_, t| now.saturating_sub(*t) < ARM_MS);
        if !confirm {
            a.insert(key.to_string(), now);
            return Ok(false);
        }
        if a.remove(key).is_none() {
            bail!("tap once more to confirm (the confirmation expired)");
        }
        Ok(true)
    }

    fn set_job(&self, key: &str, state: &'static str, code: Option<i32>, tail: &str, now: u64) {
        Self::lock(&self.jobs).insert(key.into(), Job { state, code, at_ms: now, tail: tail_of(tail) });
    }

    fn running(&self, key: &str) -> bool {
        Self::lock(&self.jobs).get(key).is_some_and(|j| j.state == "running")
    }

    fn background(&self, f: impl FnOnce() + Send + 'static) {
        if self.inline {
            f();
        } else {
            std::thread::spawn(f);
        }
    }

    fn need_supported(&self) -> Result<()> {
        if !self.sys.supported() {
            bail!("not supported on this operating system");
        }
        Ok(())
    }

    // ------------------------------------------------------------ jobs

    /// Run a launch to completion in the background and record the result under `key`.
    fn run_job(self: &Arc<Self>, key: String, l: Launch, cwd: Option<String>, timeout: Duration, clock: Arc<dyn crate::server::Clock>) -> Result<Value> {
        if self.running(&key) {
            bail!("it is still running");
        }
        self.set_job(&key, "running", None, "", clock.now_ms());
        let me = self.clone();
        self.background(move || {
            let r = me.sys.run(&l.program, &l.args, cwd.as_deref(), timeout, OUT_BYTES);
            let now = clock.now_ms();
            match r {
                Ok((out, Some(0))) => me.set_job(&key, "ok", Some(0), &out, now),
                Ok((out, code)) => me.set_job(&key, "fail", code, &out, now),
                Err(e) => me.set_job(&key, "fail", None, &e.to_string(), now),
            }
        });
        Ok(Value::Null)
    }

    fn run_macro(self: &Arc<Self>, key: String, steps: Vec<Step>, clock: Arc<dyn crate::server::Clock>) -> Result<Value> {
        if self.running(&key) {
            bail!("the macro is still running");
        }
        self.set_job(&key, "running", None, "", clock.now_ms());
        let me = self.clone();
        self.background(move || {
            let mut result: Result<()> = Ok(());
            for s in steps {
                result = match s {
                    Step::Keys(k) => me.sys.keys(&k),
                    Step::Wait(ms) => {
                        if !me.inline {
                            std::thread::sleep(Duration::from_millis(ms));
                        }
                        Ok(())
                    }
                    Step::Type(t) => me.sys.type_text(&t),
                    Step::Launch(l) => me.sys.spawn(&l.program, &l.args),
                };
                if result.is_err() {
                    break;
                }
            }
            let now = clock.now_ms();
            match result {
                Ok(()) => me.set_job(&key, "ok", Some(0), "", now),
                Err(e) => me.set_job(&key, "fail", None, &e.to_string(), now),
            }
        });
        Ok(Value::Null)
    }

    // ------------------------------------------------------------ actions

    fn handle(self: &Arc<Self>, ctx: &ProviderCtx, w: &Widget, action: &str, args: &Value) -> Result<Value> {
        self.need_supported()?;
        let now = ctx.clock.now_ms();
        let confirm = args.get("confirm").and_then(Value::as_bool).unwrap_or(false);
        let index = args.get("index").and_then(Value::as_u64).map(|i| i as usize);
        match (action, w.kind.as_str()) {
            ("deck.run", kind) => self.run_item(ctx, w, kind, index.ok_or_else(|| anyhow!("index missing"))?, confirm, now),
            ("deck.stop", "dev-servers") => {
                let i = index.ok_or_else(|| anyhow!("index missing"))?;
                parse_items(&w.kind, &opt_lines(w, "items")).get(i).ok_or_else(|| anyhow!("no such server"))?;
                let key = format!("{}:{i}", w.id);
                if !self.confirm(&format!("stop:{key}"), confirm, now)? {
                    return Ok(json!({ "armed": true }));
                }
                self.stop_server(&key, now);
                Ok(Value::Null)
            }
            ("deck.service", "services") => self.service(ctx, w, index, args, confirm, now),
            ("deck.plan", "power-plans") => self.plan(w, args),
            ("deck.desktop", "desktops") => self.desktop(w, args, index),
            ("deck.system", "system-keys") => {
                self.rate(now)?;
                match args.get("op").and_then(Value::as_str).unwrap_or("") {
                    "lock" if opt_bool(w, "showLock", true) => self.sys.lock()?,
                    "display-off" if opt_bool(w, "showDisplayOff", true) => self.sys.display_off()?,
                    other => bail!("'{other}' is not enabled for this widget"),
                }
                Ok(Value::Null)
            }
            ("deck.power", "power-controls") => self.power(w, args, confirm, now),
            (a, k) => bail!("'{a}' does not apply to a {k} widget"),
        }
    }

    fn run_item(self: &Arc<Self>, ctx: &ProviderCtx, w: &Widget, kind: &str, i: usize, confirm: bool, now: u64) -> Result<Value> {
        let items = parse_items(kind, &opt_lines(w, "items"));
        let it = items.get(i).ok_or_else(|| anyhow!("no such entry"))?;
        let key = format!("{}:{i}", w.id);
        self.rate(now)?;
        let timeout = Duration::from_secs(opt_u64(w, "timeout", 30, 2, 3600));
        match kind {
            "app-dock" => {
                let l = parse_launch(it.part(0))?;
                self.sys.spawn(&l.program, &l.args)?;
            }
            "hotkeys" => self.sys.keys(it.part(0))?,
            "macro-pad" => return self.run_macro(key, parse_macro(it.part(0))?, ctx.clock.clone()),
            "snippets" => self.sys.type_text(&parse_snippet(it.part(1))?)?,
            "script-pad" => return self.run_job(key, parse_command(it.part(0))?, None, timeout, ctx.clock.clone()),
            "task-runner" => {
                let cwd = Some(it.part(1).to_string()).filter(|c| !c.is_empty());
                return self.run_job(key, parse_command(it.part(0))?, cwd, timeout, ctx.clock.clone());
            }
            "dev-servers" => return self.start_server(&key, it, now),
            "project-launcher" => {
                let path = it.part(0);
                if !std::path::Path::new(path).exists() {
                    bail!("'{path}' does not exist");
                }
                let opener = opt_str(w, "opener");
                let l = if opener.is_empty() {
                    open_launch(path)
                } else {
                    Launch { program: opener.to_string(), args: vec![path.to_string()] }
                };
                self.sys.spawn(&l.program, &l.args)?;
            }
            "display-profiles" => {
                let l = parse_display(it.part(0))?;
                self.sys.spawn(&l.program, &l.args)?;
            }
            "window-layouts" => {
                let script = layout_script(&parse_rules(it.part(0))?);
                return self.run_job(key, shell(&script), None, Duration::from_secs(15), ctx.clock.clone());
            }
            "midi-pad" => return self.midi(w, it, now),
            "osc-pad" => {
                let host = opt_str(w, "host");
                let port = opt_u64(w, "port", 9000, 1, 65535) as u16;
                if host.is_empty() {
                    bail!("set the target host in the widget settings");
                }
                let (addr, a) = parse_osc(it.part(0))?;
                self.sys.udp(host, port, &osc_encode(&addr, &a))?;
            }
            "workflow-runner" => return self.workflow(ctx, w, it, &key, confirm, now),
            other => bail!("{other} has no runnable entries"),
        }
        Ok(Value::Null)
    }

    fn midi(&self, w: &Widget, it: &Item, _now: u64) -> Result<Value> {
        let device = opt_str(w, "device");
        if device.is_empty() {
            bail!("set the MIDI output device in the widget settings");
        }
        let m = parse_midi(it.part(0), opt_u64(w, "channel", 1, 1, 16) as u8)?;
        self.sys.midi(device, &m.on)?;
        if let Some(off) = m.off {
            let hold = opt_u64(w, "hold", 150, 20, 5000);
            if !self.inline {
                std::thread::sleep(Duration::from_millis(hold));
            }
            self.sys.midi(device, &off)?;
        }
        Ok(Value::Null)
    }

    fn start_server(&self, key: &str, it: &Item, now: u64) -> Result<Value> {
        let mut servers = Self::lock(&self.servers);
        if let Some(s) = servers.get_mut(key) {
            if s.running() {
                bail!("it is already running");
            }
        }
        servers.retain(|_, s| s.running());
        if servers.len() >= 8 {
            bail!("too many servers running");
        }
        let l = parse_command(it.part(0))?;
        let cwd = Some(it.part(1)).filter(|c| !c.is_empty());
        let s = self.sys.start_server(&l.program, &l.args, cwd)?;
        servers.insert(key.to_string(), s);
        drop(servers);
        self.set_job(key, "running", None, "", now);
        Ok(Value::Null)
    }

    fn stop_server(&self, key: &str, now: u64) {
        let s = Self::lock(&self.servers).remove(key);
        if let Some(mut s) = s {
            s.stop();
            self.set_job(key, "stopped", None, &s.tail(), now);
        }
    }

    /// Stop every server (agent shutdown).
    #[allow(dead_code)]
    pub fn stop_all(&self) {
        let all: Vec<_> = Self::lock(&self.servers).drain().collect();
        for (_, mut s) in all {
            s.stop();
        }
    }

    fn service(self: &Arc<Self>, ctx: &ProviderCtx, w: &Widget, index: Option<usize>, args: &Value, confirm: bool, now: u64) -> Result<Value> {
        let i = index.ok_or_else(|| anyhow!("index missing"))?;
        let items = parse_items("services", &opt_lines(w, "items"));
        let name = items.get(i).ok_or_else(|| anyhow!("no such service"))?.part(0).to_string();
        if !valid_service_name(&name) {
            bail!("'{name}' is not a valid service name");
        }
        let op = args.get("op").and_then(Value::as_str).unwrap_or("");
        self.rate(now)?;
        match op {
            "start" => {
                let (out, code) = self.sys.run("sc.exe", &["start".into(), name], None, Duration::from_secs(8), OUT_BYTES)?;
                if code != Some(0) {
                    bail!("{}", sc_error(&out));
                }
                Ok(Value::Null)
            }
            "stop" | "restart" => {
                if !opt_bool(w, "allowStop", false) {
                    bail!("stopping is switched off for this widget");
                }
                if !self.confirm(&format!("svc:{}:{i}:{op}", w.id), confirm, now)? {
                    return Ok(json!({ "armed": true }));
                }
                if op == "stop" {
                    let (out, code) = self.sys.run("sc.exe", &["stop".into(), name], None, Duration::from_secs(8), OUT_BYTES)?;
                    if code != Some(0) {
                        bail!("{}", sc_error(&out));
                    }
                    return Ok(Value::Null);
                }
                let me = self.clone();
                let key = format!("{}:{i}", w.id);
                if self.running(&key) {
                    bail!("a restart is already running");
                }
                self.set_job(&key, "running", None, "", now);
                let clock = ctx.clock.clone();
                self.background(move || {
                    let r = me.restart(&name);
                    match r {
                        Ok(()) => me.set_job(&key, "ok", Some(0), "", clock.now_ms()),
                        Err(e) => me.set_job(&key, "fail", None, &e.to_string(), clock.now_ms()),
                    }
                });
                Ok(Value::Null)
            }
            other => bail!("unknown service operation '{other}'"),
        }
    }

    fn restart(&self, name: &str) -> Result<()> {
        let t = Duration::from_secs(8);
        let (out, code) = self.sys.run("sc.exe", &["stop".into(), name.into()], None, t, OUT_BYTES)?;
        if code != Some(0) && !out.contains("1062") {
            bail!("{}", sc_error(&out));
        }
        for _ in 0..16 {
            let (q, _) = self.sys.run("sc.exe", &["query".into(), name.into()], None, t, OUT_BYTES)?;
            if parse_sc_state(&q) == "stopped" {
                break;
            }
            if !self.inline {
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        let (out, code) = self.sys.run("sc.exe", &["start".into(), name.into()], None, t, OUT_BYTES)?;
        if code != Some(0) {
            bail!("{}", sc_error(&out));
        }
        Ok(())
    }

    fn plan(&self, w: &Widget, args: &Value) -> Result<Value> {
        let guid = args.get("guid").and_then(Value::as_str).unwrap_or("").to_lowercase();
        let plans = self.list_plans()?;
        let only: Vec<String> = opt_lines(w, "plans").iter().map(|p| p.to_lowercase()).collect();
        let p = plans
            .iter()
            .find(|p| p.guid == guid)
            .filter(|p| only.is_empty() || only.contains(&p.name.to_lowercase()))
            .ok_or_else(|| anyhow!("that power plan is not available for this widget"))?;
        let (out, code) = self.sys.run("powercfg.exe", &["/setactive".into(), p.guid.clone()], None, Duration::from_secs(8), OUT_BYTES)?;
        if code != Some(0) {
            bail!("powercfg failed: {}", tail_of(&out));
        }
        Ok(Value::Null)
    }

    fn list_plans(&self) -> Result<Vec<Plan>> {
        let (out, _) = self.sys.run("powercfg.exe", &["/list".into()], None, Duration::from_secs(6), OUT_BYTES)?;
        Ok(parse_plans(&out))
    }

    fn desktop_state(&self) -> Option<(usize, usize)> {
        let t = Duration::from_secs(4);
        let base = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer";
        let (ids, _) = self.sys.run("reg.exe", &["query".into(), format!(r"{base}\VirtualDesktops"), "/v".into(), "VirtualDesktopIDs".into()], None, t, OUT_BYTES).ok()?;
        let (cur, _) = self.sys.run("reg.exe", &["query".into(), format!(r"{base}\SessionInfo"), "/s".into(), "/v".into(), "CurrentVirtualDesktop".into()], None, t, OUT_BYTES).ok()?;
        desktop_position(&reg_binary(&ids, "VirtualDesktopIDs")?, &reg_binary(&cur, "CurrentVirtualDesktop")?)
    }

    fn desktop(&self, w: &Widget, args: &Value, index: Option<usize>) -> Result<Value> {
        let count = opt_u64(w, "count", 4, 2, 9) as usize;
        let op = args.get("op").and_then(Value::as_str).unwrap_or("");
        let steps: Vec<&str> = match op {
            "prev" => vec!["ctrl+win+left"],
            "next" => vec!["ctrl+win+right"],
            "goto" => {
                let target = index.filter(|i| *i < count).ok_or_else(|| anyhow!("no such desktop"))?;
                let (cur, _) = self.desktop_state().ok_or_else(|| anyhow!("cannot read the current desktop"))?;
                let mut v = Vec::new();
                for _ in 0..cur.saturating_sub(target) {
                    v.push("ctrl+win+left");
                }
                for _ in 0..target.saturating_sub(cur) {
                    v.push("ctrl+win+right");
                }
                v
            }
            other => bail!("unknown desktop operation '{other}'"),
        };
        for k in steps {
            self.sys.keys(k)?;
            if !self.inline {
                std::thread::sleep(Duration::from_millis(120));
            }
        }
        Ok(Value::Null)
    }

    fn power(&self, w: &Widget, args: &Value, confirm: bool, now: u64) -> Result<Value> {
        if !opt_bool(w, "enabled", false) {
            bail!("power actions are switched off in this widget's settings");
        }
        let op = args.get("op").and_then(Value::as_str).unwrap_or("");
        let (flag, cmd): (&str, (&str, Vec<&str>)) = match op {
            "sleep" => ("showSleep", ("rundll32.exe", vec!["powrprof.dll,SetSuspendState", "0,1,0"])),
            "hibernate" => ("showHibernate", ("shutdown.exe", vec!["/h"])),
            "restart" => ("showRestart", ("shutdown.exe", vec!["/r", "/t", "10"])),
            "shutdown" => ("showShutdown", ("shutdown.exe", vec!["/s", "/t", "10"])),
            "abort" => ("", ("shutdown.exe", vec!["/a"])),
            other => bail!("unknown power operation '{other}'"),
        };
        if !flag.is_empty() && !opt_bool(w, flag, op != "hibernate") {
            bail!("'{op}' is not enabled for this widget");
        }
        if op != "abort" {
            if !self.confirm(&format!("power:{op}"), confirm, now)? {
                return Ok(json!({ "armed": true }));
            }
            let mut last = Self::lock(&self.last_power);
            if last.is_some_and(|t| now.saturating_sub(t) < POWER_GAP_MS) {
                bail!("a power action was just requested, wait a moment");
            }
            *last = Some(now);
        }
        let a: Vec<String> = cmd.1.iter().map(|s| s.to_string()).collect();
        self.sys.run(cmd.0, &a, None, Duration::from_secs(10), 512)?;
        Ok(Value::Null)
    }

    fn workflow(&self, ctx: &ProviderCtx, w: &Widget, it: &Item, key: &str, confirm: bool, now: u64) -> Result<Value> {
        let (repo, wf, git_ref) = (it.part(0), it.part(1), Some(it.part(2)).filter(|r| !r.is_empty()).unwrap_or("main"));
        if !valid_repo(repo) || !valid_workflow(wf) || !valid_ref(git_ref) {
            bail!("the line needs owner/repo | workflow.yml | branch");
        }
        let secret = Some(opt_str(w, "secret")).filter(|s| !s.is_empty()).unwrap_or("github_token");
        let token = ctx.secrets.get(secret).ok_or_else(|| anyhow!("store the GitHub token as the secret '{secret}' first"))?;
        if !self.confirm(&format!("wf:{key}"), confirm, now)? {
            return Ok(json!({ "armed": true }));
        }
        let url = format!("https://api.github.com/repos/{repo}/actions/workflows/{wf}/dispatches");
        let auth = format!("Bearer {token}");
        let http = crate::platform::HttpClient::without_redirects(Duration::from_secs(8));
        let r = http.post_json(&url, &json!({ "ref": git_ref }), &[("Authorization", &auth), ("Accept", "application/vnd.github+json"), ("X-GitHub-Api-Version", "2022-11-28")]);
        // GitHub answers 204 without a body: the "not JSON" error is the success case
        let result = match r {
            Ok(_) => Ok(()),
            Err(e) if e.to_string().contains("not JSON") => Ok(()),
            Err(e) => Err(anyhow!("{}", e.to_string().replace(&token, "***"))),
        };
        match &result {
            Ok(()) => self.set_job(key, "ok", Some(0), "dispatched", now),
            Err(e) => self.set_job(key, "fail", None, &e.to_string(), now),
        }
        result.map(|_| Value::Null)
    }

    // ------------------------------------------------------------ feeds

    fn jobs_feed(&self, now: u64) -> Value {
        let mut servers = Self::lock(&self.servers);
        let mut ended = Vec::new();
        for (k, s) in servers.iter_mut() {
            if !s.running() {
                ended.push(k.clone());
            }
        }
        let mut jobs = Self::lock(&self.jobs);
        for k in ended {
            if let Some(s) = servers.remove(&k) {
                let tail = s.tail();
                jobs.insert(k, Job { state: "stopped", code: None, at_ms: now, tail: tail_of(&tail) });
            }
        }
        for (k, s) in servers.iter() {
            if let Some(j) = jobs.get_mut(k) {
                j.tail = tail_of(&s.tail());
            }
        }
        let map: serde_json::Map<String, Value> = jobs
            .iter()
            .map(|(k, j)| (k.clone(), json!({ "state": j.state, "code": j.code, "since_ms": now.saturating_sub(j.at_ms), "tail": j.tail })))
            .collect();
        json!({ "supported": self.sys.supported(), "jobs": map })
    }

    fn services_feed(&self, param: &str) -> Result<Value> {
        let mut out = Vec::new();
        for entry in param.split(',').take(MAX_ITEMS) {
            let name = entry.rsplit('|').next().unwrap_or("").trim();
            if !valid_service_name(name) {
                continue;
            }
            let (text, _) = self.sys.run("sc.exe", &["query".into(), name.into()], None, Duration::from_secs(4), OUT_BYTES)?;
            out.push(json!({ "name": name, "state": parse_sc_state(&text) }));
        }
        Ok(json!({ "supported": true, "services": out }))
    }
}

fn sc_error(out: &str) -> String {
    let t = tail_of(out);
    if t.contains("5:") || t.to_lowercase().contains("access is denied") {
        "access denied: run the agent as administrator to control this service".into()
    } else if t.is_empty() {
        "the service command failed".into()
    } else {
        t
    }
}

// ---------------------------------------------------------------- registration

struct DeckFeed {
    deck: Arc<Deck>,
    name: &'static str,
    secs: u64,
}

impl Provider for DeckFeed {
    fn name(&self) -> &'static str {
        self.name
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(self.secs)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        if !self.deck.sys.supported() {
            return Ok(json!({ "supported": false }));
        }
        match self.name {
            "deck-jobs" => Ok(self.deck.jobs_feed(ctx.clock.now_ms())),
            "deck-services" => self.deck.services_feed(param.unwrap_or("")),
            "deck-plans" => {
                let plans: Vec<Value> = self.deck.list_plans()?.iter().map(|p| json!({ "guid": p.guid, "name": p.name, "active": p.active })).collect();
                Ok(json!({ "supported": true, "plans": plans }))
            }
            _ => Ok(match self.deck.desktop_state() {
                Some((c, t)) => json!({ "supported": true, "current": c, "total": t }),
                None => json!({ "supported": true }),
            }),
        }
    }
}

struct Actions(Arc<Deck>);
impl ActionHandler for Actions {
    fn actions(&self) -> &'static [&'static str] {
        &["deck.run", "deck.stop", "deck.service", "deck.plan", "deck.desktop", "deck.system", "deck.power"]
    }
    fn handle(&self, ctx: &ProviderCtx, w: &Widget, action: &str, args: &Value) -> Result<Value> {
        self.0.handle(ctx, w, action, args)
    }
}

pub fn register(reg: &mut Registry) {
    register_with(reg, Deck::new(Arc::new(RealSys), false));
}

fn register_with(reg: &mut Registry, deck: Arc<Deck>) {
    for (name, secs) in [("deck-jobs", 1), ("deck-services", 3), ("deck-plans", 5), ("deck-desktops", 2)] {
        reg.register_provider(Box::new(DeckFeed { deck: deck.clone(), name, secs }));
    }
    reg.register_action_handler(Box::new(Actions(deck)));
}

#[cfg(test)]
#[path = "deck_control/tests.rs"]
mod tests;
