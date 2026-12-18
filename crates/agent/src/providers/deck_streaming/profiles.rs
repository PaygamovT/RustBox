//! `meeting-profile` and `focus-profile`: named routines written in the widget's `profiles` option,
//! one per line: `Name: step; step; step`. Action `profile.run {name}`.
//!
//! Steps (the only things a routine can do):
//! `keys <shortcut>`, `focus <process[,process]>`, `wait <ms>` (up to 3000, 5000 per routine),
//! `obs-scene <scene>`, `obs-record start|stop`, `obs-camera on|off`, `obs-replay on|off`,
//! `obs-stream stop` (a routine can never go live).
//!
//! Safety: the routine is parsed from the widget's current options at the moment of the tap and
//! validated completely before the first step runs; OBS scene names are checked against OBS's live
//! list; `control` must be on; OBS only gets connected when a step needs it.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::Value;

use super::keys::{parse_combo, parse_processes, Combo, Desktop};
use crate::platform::{ActionHandler, ProviderCtx};
use crate::providers::computer_apps::obs::{Obs, DEFAULT_URL};

const MAX_STEPS: usize = 16;
const MAX_WAIT_MS: u64 = 3000;
const MAX_TOTAL_WAIT_MS: u64 = 5000;

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Keys(Combo),
    Focus(Vec<String>),
    Wait(u64),
    ObsScene(String),
    ObsRecord(bool),
    ObsCamera(bool),
    ObsReplay(bool),
    ObsStreamStop,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub name: String,
    pub steps: Result<Vec<Step>, String>,
}

fn on_off(arg: &str, on: &str, off: &str) -> Result<bool> {
    match arg.trim() {
        a if a == on => Ok(true),
        a if a == off => Ok(false),
        _ => bail!("expected {on} or {off}"),
    }
}

pub fn parse_step(text: &str) -> Result<Step> {
    let t = text.trim();
    let (word, arg) = t.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((t, ""));
    Ok(match word.to_lowercase().as_str() {
        "keys" => Step::Keys(parse_combo(arg, true)?),
        "focus" => {
            let p = parse_processes(arg)?;
            if p.is_empty() {
                bail!("focus needs a program name");
            }
            Step::Focus(p)
        }
        "wait" => {
            let ms: u64 = arg.trim_end_matches("ms").trim().parse().map_err(|_| anyhow!("wait needs milliseconds"))?;
            if ms > MAX_WAIT_MS {
                bail!("a wait is at most {MAX_WAIT_MS} ms");
            }
            Step::Wait(ms)
        }
        "obs-scene" if !arg.is_empty() => Step::ObsScene(arg.to_string()),
        "obs-record" => Step::ObsRecord(on_off(arg, "start", "stop")?),
        "obs-camera" => Step::ObsCamera(on_off(arg, "on", "off")?),
        "obs-replay" => Step::ObsReplay(on_off(arg, "on", "off")?),
        "obs-stream" if arg == "stop" => Step::ObsStreamStop,
        "obs-stream" => bail!("a routine can only stop a stream, never start one"),
        "" => bail!("empty step"),
        other => bail!("unknown step '{other}'"),
    })
}

/// All routines of the option text. A broken routine is kept with its error so the good ones still work.
pub fn parse_profiles(text: &str) -> Vec<Profile> {
    let mut out: Vec<Profile> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let Some((name, steps)) = line.split_once(':') else { continue };
        let name = name.trim();
        if name.is_empty() || out.iter().any(|p| p.name == name) {
            continue;
        }
        let parsed: Result<Vec<Step>, String> = (|| {
            let list: Vec<&str> = steps.split(';').map(str::trim).filter(|s| !s.is_empty()).collect();
            if list.is_empty() {
                bail!("no steps");
            }
            if list.len() > MAX_STEPS {
                bail!("at most {MAX_STEPS} steps");
            }
            let mut v = Vec::new();
            for (i, s) in list.iter().enumerate() {
                v.push(parse_step(s).map_err(|e| anyhow!("step {}: {e}", i + 1))?);
            }
            let total: u64 = v.iter().map(|s| if let Step::Wait(m) = s { *m } else { 0 }).sum();
            if total > MAX_TOTAL_WAIT_MS {
                bail!("the waits add up to more than {MAX_TOTAL_WAIT_MS} ms");
            }
            Ok(v)
        })()
        .map_err(|e| e.to_string());
        out.push(Profile { name: name.to_string(), steps: parsed });
    }
    out
}

pub struct ProfileActions(pub Arc<dyn Desktop>);

fn obs_of<'a>(slot: &'a mut Option<Obs>, ctx: &ProviderCtx, w: &Widget) -> Result<&'a mut Obs> {
    if slot.is_none() {
        let url = w.options.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()).unwrap_or(DEFAULT_URL);
        let secret = w.options.get("password").and_then(Value::as_str).unwrap_or("");
        let pw = (!secret.is_empty()).then(|| ctx.secrets.get(secret)).flatten();
        let o = Obs::connect(url, pw.as_deref()).map_err(|e| anyhow!("{}", ctx.secrets.redact(&format!("{e}"))))?;
        *slot = Some(o);
    }
    slot.as_mut().ok_or_else(|| anyhow!("OBS is not connected"))
}

fn run_obs(o: &mut Obs, step: &Step) -> Result<()> {
    let active = |o: &mut Obs, kind: &str| -> Result<bool> { Ok(o.request(kind, None)?["outputActive"].as_bool().unwrap_or(false)) };
    match step {
        Step::ObsScene(name) => {
            let (_, scenes) = o.scenes()?;
            if !scenes.iter().any(|s| s == name) {
                bail!("OBS has no scene named '{name}'");
            }
            o.request("SetCurrentProgramScene", Some(serde_json::json!({ "sceneName": name })))?;
        }
        Step::ObsRecord(on) => {
            if active(o, "GetRecordStatus")? != *on {
                o.request(if *on { "StartRecord" } else { "StopRecord" }, None)?;
            }
        }
        Step::ObsCamera(on) => {
            if active(o, "GetVirtualCamStatus")? != *on {
                o.request(if *on { "StartVirtualCam" } else { "StopVirtualCam" }, None)?;
            }
        }
        Step::ObsReplay(on) => {
            if active(o, "GetReplayBufferStatus")? != *on {
                o.request(if *on { "StartReplayBuffer" } else { "StopReplayBuffer" }, None)?;
            }
        }
        Step::ObsStreamStop => {
            if active(o, "GetStreamStatus")? {
                o.request("StopStream", None)?;
            }
        }
        _ => {}
    }
    Ok(())
}

impl ActionHandler for ProfileActions {
    fn actions(&self) -> &'static [&'static str] {
        &["profile.run"]
    }
    fn handle(&self, ctx: &ProviderCtx, w: &Widget, _action: &str, args: &Value) -> Result<Value> {
        if !matches!(w.kind.as_str(), "meeting-profile" | "focus-profile") {
            bail!("not a profile widget");
        }
        if w.options.get("control").and_then(Value::as_bool) != Some(true) {
            bail!("running routines is turned off in the widget's settings");
        }
        let want = args["name"].as_str().unwrap_or("");
        let text = w.options.get("profiles").and_then(Value::as_str).unwrap_or("");
        let profile = parse_profiles(text).into_iter().find(|p| p.name == want).ok_or_else(|| anyhow!("unknown routine"))?;
        let steps = profile.steps.map_err(|e| anyhow!("routine '{}': {e}", profile.name))?;
        let mut obs: Option<Obs> = None;
        let res = (|| -> Result<()> {
            for (i, step) in steps.iter().enumerate() {
                let r = match step {
                    Step::Keys(c) => self.0.press(c),
                    Step::Focus(p) => self.0.focus(p),
                    Step::Wait(ms) => {
                        std::thread::sleep(Duration::from_millis(*ms));
                        Ok(())
                    }
                    s => obs_of(&mut obs, ctx, w).and_then(|o| run_obs(o, s)),
                };
                r.map_err(|e| anyhow!("step {}: {}", i + 1, ctx.secrets.redact(&format!("{e}"))))?;
            }
            Ok(())
        })();
        if let Some(o) = obs {
            o.close();
        }
        res.map(|_| Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::super::keys::recorder::Recorder;
    use super::super::obsdeck::stub;
    use super::*;
    use crate::platform::{HttpClient, MemSecretStore, WidgetDataStore};
    use crate::server::ManualClock;
    use serde_json::json;

    fn ctx() -> ProviderCtx {
        let dir = std::env::temp_dir();
        ProviderCtx {
            secrets: Arc::new(MemSecretStore::new()),
            data_dir: dir.clone(),
            widget_data: Arc::new(WidgetDataStore::open(dir.join("rb-profile-test")).unwrap()),
            http: HttpClient::default(),
            clock: Arc::new(ManualClock::new(1)),
        }
    }

    fn widget(kind: &str, url: &str, control: bool, profiles: &str) -> Widget {
        let o = json!({ "url": url, "control": control, "profiles": profiles });
        Widget { id: "w".into(), kind: kind.into(), x: 0, y: 0, w: 6, h: 4, options: o.as_object().unwrap().clone() }
    }

    const TEXT: &str = "# my routines\nStart: focus Zoom; keys ctrl+shift+m; wait 10; obs-scene Chat; obs-camera off; obs-replay on\nBad: obs-stream start\nWorse: keys win+d\nEmpty:\nNo colon here\nStart: obs-record stop\nLong: wait 3000; wait 3000";

    #[test]
    fn profiles_are_parsed_with_per_routine_errors() {
        let p = parse_profiles(TEXT);
        let names: Vec<&str> = p.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Start", "Bad", "Worse", "Empty", "Long"], "duplicates and lines without a colon are skipped");
        assert_eq!(p[0].steps.as_ref().unwrap().len(), 6);
        assert!(p[1].steps.as_ref().unwrap_err().contains("never start"));
        assert!(p[2].steps.as_ref().unwrap_err().contains("step 1"));
        assert!(p[3].steps.is_err());
        assert!(p[4].steps.as_ref().unwrap_err().contains("add up"));
        assert!(parse_step("obs-scene").is_err());
        assert!(parse_step("wait 99999").is_err());
        assert!(parse_step("rm -rf").is_err());
        assert!(parse_step("obs-record maybe").is_err());
    }

    #[test]
    fn running_a_routine_checks_config_and_live_names() {
        let log: stub::Log = Default::default();
        let url = stub::start(None, log.clone());
        let rec = Arc::new(Recorder::default());
        let h = ProfileActions(rec.clone());
        let c = ctx();
        let run = |w: &Widget, name: &str| h.handle(&c, w, "profile.run", &json!({ "name": name }));
        let off = widget("meeting-profile", &url, false, TEXT);
        assert!(run(&off, "Start").is_err());
        let w = widget("meeting-profile", &url, true, TEXT);
        assert!(run(&w, "Bad").is_err() && run(&w, "Worse").is_err() && run(&w, "Nope").is_err());
        assert!(rec.log.lock().unwrap().is_empty() && log.lock().unwrap().is_empty(), "nothing ran");
        assert!(run(&widget("clock", &url, true, TEXT), "Start").is_err());
        run(&w, "Start").unwrap();
        assert_eq!(*rec.log.lock().unwrap(), ["focus:Zoom", "key:ctrl+shift+m"]);
        let l = log.lock().unwrap().clone();
        assert!(l.iter().any(|x| x.starts_with("SetCurrentProgramScene") && x.contains("Chat")));
        assert!(l.iter().any(|x| x.starts_with("StopVirtualCam")), "camera is on in the stub, so it is stopped");
        assert!(l.iter().any(|x| x.starts_with("StartReplayBuffer")));
        // a scene OBS does not have fails the routine and names the step
        let w2 = widget("focus-profile", &url, true, "Go: obs-scene Missing; keys ctrl+m");
        let e = run(&w2, "Go").unwrap_err().to_string();
        assert!(e.contains("step 1") && e.contains("Missing"), "{e}");
        assert!(!rec.log.lock().unwrap().iter().any(|x| x == "key:ctrl+m"));
    }

    #[test]
    fn routines_without_obs_steps_never_connect() {
        let rec = Arc::new(Recorder::default());
        let h = ProfileActions(rec.clone());
        let w = widget("focus-profile", "ws://127.0.0.1:1", true, "Deep work: focus Code; keys ctrl+shift+f");
        h.handle(&ctx(), &w, "profile.run", &json!({ "name": "Deep work" })).unwrap();
        assert_eq!(*rec.log.lock().unwrap(), ["focus:Code", "key:ctrl+shift+f"]);
        let w = widget("focus-profile", "ws://127.0.0.1:1", true, "X: obs-camera on");
        let e = h.handle(&ctx(), &w, "profile.run", &json!({ "name": "X" })).unwrap_err().to_string();
        assert!(e.contains("step 1") && e.contains("not running"), "{e}");
    }
}
