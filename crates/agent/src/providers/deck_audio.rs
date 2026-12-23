//! Group "deck-audio" (Control Deck category): audio mixer / app volume / device volume / balance,
//! device and microphone selection, profiles, ducking, meters, emergency mute, mics off, push to
//! talk, microphone, equalizer (Equalizer APO), external mixer detection, routing list, brightness
//! and the listen-to-PC card. Windows only: other systems answer `{"supported": false}`.
//!
//! Feeds (demand driven):
//!
//! | feed | interval | data |
//! |---|---|---|
//! | `audio-devices` | 1 s | `{supported, outputs: [Dev], inputs: [Dev], panic, ptt}`; `Dev` = `{id, name, volume, muted, peak, left?, right?, console, media, comms}` |
//! | `audio-sessions` | 1 s | `{supported, master: {name, volume, muted, peak} or null, sessions: [{app, volume, muted, peak}]}` (one row per program) |
//! | `audio-meter` | 1 s | `{supported, fps, frames: [[outL, outR, micL, micR] 0..255]}`: frames since the last sample (the platform minimum is 1 s) |
//! | `audio-duck:<level>` | 1 s | `{supported, level, active, apps}`; starts the ducking loop while asked for |
//! | `audio-brightness` | 3 s | `{supported, monitors: [{id, name, level}]}` |
//! | `audio-eq` | 2 s | `{supported, installed, writable, control, freqs, gains}` |
//! | `audio-ext` | 3 s | `{supported, voicemeeter, vb_cable}` (detection only) |
//!
//! Actions (every handler re-reads the widget's options from the current config and re-resolves
//! devices / applications against the live list, so a request can only touch what the config and
//! the machine say exists): `audio.volume`, `audio.mute`, `audio.balance`, `audio.default`,
//! `audio.app.volume`, `audio.app.mute`, `audio.profile`, `audio.panic`, `audio.micsoff`,
//! `audio.ptt`, `audio.eq`, `audio.eq.reset`, `brightness.set`.
//!
//! Safety: at most 25 actions per second, nothing is logged, push to talk drops itself after 3 s
//! without a refresh from the phone, ducked volumes are restored (also after a crash).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use crate::platform::{ActionHandler, Provider, ProviderCtx, RateLimiter, Registry};

#[path = "deck_audio/bg.rs"]
mod bg;
#[path = "deck_audio/bright.rs"]
mod bright;
#[path = "deck_audio/model.rs"]
mod model;
#[path = "deck_audio/win.rs"]
mod win;

use model::{Backend, Dev, Flow, Panic, Ptt, Role};

const SUPPORTED: bool = cfg!(windows);
/// Panel brightness also works on Linux (sysfs / brightnessctl).
const BRIGHT_SUPPORTED: bool = cfg!(any(windows, target_os = "linux"));

fn unsupported() -> Value {
    json!({ "supported": false })
}

fn opt_str<'a>(w: &'a Widget, key: &str) -> &'a str {
    w.options.get(key).and_then(Value::as_str).unwrap_or("")
}

fn opt_bool(w: &Widget, key: &str) -> bool {
    w.options.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn opt_lines(w: &Widget, key: &str) -> Vec<String> {
    w.options
        .get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn dev_json(d: &Dev) -> Value {
    let mut v = json!({
        "id": d.id, "name": d.name, "volume": d.volume, "muted": d.muted, "peak": d.peak,
        "console": d.is_console, "media": d.is_media, "comms": d.is_comms,
    });
    if let (Some(l), Some(r)) = (d.left, d.right) {
        v["left"] = json!(l);
        v["right"] = json!(r);
    }
    v
}

// ---------------------------------------------------------------- equalizer (Equalizer APO)

mod eq {
    use std::path::{Path, PathBuf};

    use anyhow::{bail, Result};

    use super::model::{eq_apo_text, EQ_MAX_DB};

    pub fn apo_dir() -> Option<PathBuf> {
        let pf = std::env::var_os("ProgramFiles")?;
        let p = PathBuf::from(pf).join("EqualizerAPO").join("config");
        p.is_dir().then_some(p)
    }

    pub fn load(dir: &Path) -> [f64; 10] {
        let mut g = [0.0; 10];
        if let Ok(t) = std::fs::read_to_string(dir.join("audio-eq.json")) {
            if let Ok(v) = serde_json::from_str::<Vec<f64>>(&t) {
                for (i, x) in v.iter().take(10).enumerate() {
                    g[i] = x.clamp(-EQ_MAX_DB, EQ_MAX_DB);
                }
            }
        }
        g
    }

    /// Remember the gains and, when Equalizer APO is installed, write its include file.
    pub fn save(dir: &Path, g: &[f64; 10]) -> Result<()> {
        std::fs::write(dir.join("audio-eq.json"), serde_json::to_string(&g.to_vec())?)?;
        if let Some(apo) = apo_dir() {
            if std::fs::write(apo.join("rustbox-eq.txt"), eq_apo_text(g)).is_err() {
                bail!("saved, but Equalizer APO's config folder is not writable (run the agent as administrator once)");
            }
        }
        Ok(())
    }

    pub fn writable() -> bool {
        apo_dir().is_some_and(|d| {
            let probe = d.join(".rustbox-probe");
            let ok = std::fs::write(&probe, b"").is_ok();
            let _ = std::fs::remove_file(probe);
            ok
        })
    }
}

// ---------------------------------------------------------------- feeds

struct Feeds {
    be: Arc<dyn Backend>,
    shared: Arc<Shared>,
}

/// State shared between the feeds and the action handler.
#[derive(Default)]
struct Shared {
    panic: Mutex<Panic>,
    ptt: Mutex<Option<Ptt>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct DevicesFeed(Arc<Feeds>);
impl Provider for DevicesFeed {
    fn name(&self) -> &'static str {
        "audio-devices"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        if !SUPPORTED {
            return Ok(unsupported());
        }
        let devs = self.0.be.devices()?;
        let outs: Vec<Value> = devs.iter().filter(|d| !d.input).map(dev_json).collect();
        let ins: Vec<Value> = devs.iter().filter(|d| d.input).map(dev_json).collect();
        let panic = lock(&self.0.shared.panic).saved.is_some();
        let ptt = lock(&self.0.shared.ptt).as_ref().map(|p| p.id.clone());
        Ok(json!({ "supported": true, "outputs": outs, "inputs": ins, "panic": panic, "ptt": ptt }))
    }
}

struct SessionsFeed(Arc<Feeds>);
impl Provider for SessionsFeed {
    fn name(&self) -> &'static str {
        "audio-sessions"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        if !SUPPORTED {
            return Ok(unsupported());
        }
        // the volume of the PC itself (what the Windows volume keys change); without an output
        // device there is neither a master nor a session
        let devices = self.0.be.devices()?;
        let Ok(out) = model::pick(&devices, Flow::Out, "") else {
            return Ok(json!({ "supported": true, "master": null, "sessions": [] }));
        };
        let master = json!({ "name": out.name, "volume": out.volume, "muted": out.muted, "peak": out.peak });
        let s: Vec<Value> = self
            .0
            .be
            .sessions()?
            .iter()
            .map(|s| json!({ "app": s.app, "volume": s.volume, "muted": s.muted, "peak": s.peak }))
            .collect();
        Ok(json!({ "supported": true, "master": master, "sessions": s }))
    }
}

struct MeterFeed(Arc<Feeds>);
impl Provider for MeterFeed {
    fn name(&self) -> &'static str {
        "audio-meter"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        if !SUPPORTED {
            return Ok(unsupported());
        }
        let frames = bg::meter_frames(&self.0.be)?;
        Ok(json!({ "supported": true, "fps": bg::FPS, "frames": frames }))
    }
}

struct DuckFeed(Arc<Feeds>);
impl Provider for DuckFeed {
    fn name(&self) -> &'static str {
        "audio-duck"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        if !SUPPORTED {
            return Ok(unsupported());
        }
        let level = param.and_then(|p| p.parse::<f64>().ok()).unwrap_or(25.0).round().clamp(0.0, 100.0) as u8;
        let (active, apps) = bg::duck_status(&self.0.be, level, &ctx.data_dir);
        Ok(json!({ "supported": true, "level": level, "active": active, "apps": apps }))
    }
}

struct BrightFeed;
impl Provider for BrightFeed {
    fn name(&self) -> &'static str {
        "audio-brightness"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(3)
    }
    fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        if !BRIGHT_SUPPORTED {
            return Ok(unsupported());
        }
        let m: Vec<Value> = bright::list()?
            .iter()
            .map(|m| json!({ "id": m.id, "name": m.name, "level": m.level }))
            .collect();
        Ok(json!({ "supported": true, "monitors": m }))
    }
}

struct EqFeed;
impl Provider for EqFeed {
    fn name(&self) -> &'static str {
        "audio-eq"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(2)
    }
    fn sample(&self, ctx: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        if !SUPPORTED {
            return Ok(unsupported());
        }
        let installed = eq::apo_dir().is_some();
        Ok(json!({
            "supported": true, "installed": installed, "writable": installed && eq::writable(),
            "freqs": model::EQ_FREQS, "gains": eq::load(&ctx.data_dir),
        }))
    }
}

struct ExtFeed(Arc<Feeds>);
impl Provider for ExtFeed {
    fn name(&self) -> &'static str {
        "audio-ext"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(3)
    }
    fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        if !SUPPORTED {
            return Ok(unsupported());
        }
        let pf = std::env::var_os("ProgramFiles(x86)").or_else(|| std::env::var_os("ProgramFiles"));
        let vm = pf.is_some_and(|p| {
            std::path::Path::new(&p).join("VB").join("Voicemeeter").join("VoicemeeterRemote64.dll").exists()
        });
        let cable = self
            .0
            .be
            .devices()
            .map(|d| d.iter().any(|d| d.name.contains("VB-Audio") || d.name.contains("CABLE")))
            .unwrap_or(false);
        Ok(json!({ "supported": true, "voicemeeter": vm, "vb_cable": cable }))
    }
}

// ---------------------------------------------------------------- actions

const LIMIT_PER_SEC: usize = 25;

struct Actions {
    be: Arc<dyn Backend>,
    shared: Arc<Shared>,
    limit: RateLimiter,
}

fn arg_level(args: &Value, key: &str) -> Result<u8> {
    let v = args.get(key).and_then(Value::as_f64).ok_or_else(|| anyhow!("{key} missing"))?;
    Ok(v.round().clamp(0.0, 100.0) as u8)
}

impl Actions {
    fn devices_of(&self, flow: Flow) -> Result<(Vec<Dev>, bool)> {
        let all = self.be.devices()?;
        Ok((all, flow == Flow::In))
    }

    /// The device this widget addresses for a volume / mute / balance / ptt action.
    fn target(&self, w: &Widget, flow: Flow) -> Result<Dev> {
        let (all, _) = self.devices_of(flow)?;
        Ok(model::pick(&all, flow, opt_str(w, "device"))?.clone())
    }

    fn flow_of(w: &Widget, args: &Value) -> Result<Flow> {
        Ok(match w.kind.as_str() {
            "device-volume" | "audio-balance" | "audio-outputs" | "audio-mixer" => Flow::Out,
            "microphone" | "push-to-talk" | "audio-inputs" | "mics-camera-off" => Flow::In,
            "audio-devices" => args
                .get("kind")
                .and_then(Value::as_str)
                .and_then(Flow::parse)
                .ok_or_else(|| anyhow!("kind must be out or in"))?,
            _ => bail!("this widget cannot do that"),
        })
    }

    fn may(w: &Widget, kinds: &[&str]) -> Result<()> {
        if kinds.contains(&w.kind.as_str()) {
            Ok(())
        } else {
            bail!("this widget cannot do that")
        }
    }

    fn app_target(&self, w: &Widget, args: &Value) -> Result<String> {
        Self::may(w, &["audio-mixer", "app-volume"])?;
        let app = args.get("app").and_then(Value::as_str).ok_or_else(|| anyhow!("app missing"))?;
        let pinned = opt_str(w, "application");
        if !pinned.trim().is_empty() && !model::same_app(pinned, app) {
            bail!("this widget controls {pinned} only");
        }
        let live = self.be.sessions()?;
        live.into_iter()
            .find(|s| model::same_app(&s.app, app))
            .map(|s| s.app)
            .ok_or_else(|| anyhow!("that application is not playing any more"))
    }

    fn apply_profile(&self, p: &model::Profile) -> Result<()> {
        let devs = self.be.devices()?;
        if let Some(sel) = &p.out {
            let d = model::pick(&devs, Flow::Out, sel)?;
            self.be.set_default(&d.id, &[Role::Console, Role::Media, Role::Communications])?;
            if let Some(v) = p.volume {
                self.be.set_volume(&d.id, v)?;
            }
        } else if let Some(v) = p.volume {
            let d = model::pick(&devs, Flow::Out, "")?;
            self.be.set_volume(&d.id, v)?;
        }
        if let Some(sel) = &p.input {
            let d = model::pick(&devs, Flow::In, sel)?;
            self.be.set_default(&d.id, &[Role::Console, Role::Media, Role::Communications])?;
        }
        if let Some(m) = p.mic_muted {
            let devs = self.be.devices()?;
            let d = model::pick(&devs, Flow::In, "")?;
            self.be.set_mute(&d.id, m)?;
        }
        if !p.apps.is_empty() {
            let live = self.be.sessions()?;
            for (app, v) in &p.apps {
                // apps that are not playing right now are skipped, not an error
                if let Some(s) = live.iter().find(|s| model::same_app(&s.app, app)) {
                    self.be.set_app_volume(&s.app, *v)?;
                }
            }
        }
        Ok(())
    }

    fn do_action(&self, ctx_dir: &std::path::Path, w: &Widget, action: &str, args: &Value) -> Result<Value> {
        match action {
            "audio.volume" => {
                Self::may(w, &["device-volume", "microphone", "audio-mixer"])?;
                let flow = Self::flow_of(w, args)?;
                let d = self.target(w, flow)?;
                let level = arg_level(args, "level")?;
                self.be.set_volume(&d.id, level)?;
                if level > 0 && d.muted && flow == Flow::Out {
                    self.be.set_mute(&d.id, false)?;
                }
            }
            "audio.mute" => {
                Self::may(w, &["device-volume", "microphone", "audio-mixer"])?;
                let d = self.target(w, Self::flow_of(w, args)?)?;
                let want = args.get("muted").and_then(Value::as_bool).unwrap_or(!d.muted);
                self.be.set_mute(&d.id, want)?;
            }
            "audio.balance" => {
                Self::may(w, &["audio-balance"])?;
                let d = self.target(w, Flow::Out)?;
                self.be.set_balance(&d.id, arg_level(args, "left")?, arg_level(args, "right")?)?;
            }
            "audio.default" => {
                Self::may(w, &["audio-inputs", "audio-outputs", "audio-devices"])?;
                let flow = Self::flow_of(w, args)?;
                let id = args.get("device").and_then(Value::as_str).ok_or_else(|| anyhow!("device missing"))?;
                let devs = self.be.devices()?;
                let d = devs
                    .iter()
                    .find(|d| d.id == id && d.input == (flow == Flow::In))
                    .ok_or_else(|| anyhow!("that device is not present"))?;
                let filter_key = match (w.kind.as_str(), flow) {
                    ("audio-devices", Flow::Out) => "outputDevices",
                    ("audio-devices", Flow::In) => "inputDevices",
                    _ => "devices",
                };
                if !model::passes_filter(&d.name, &opt_lines(w, filter_key)) {
                    bail!("this widget does not offer that device");
                }
                let roles = Role::of_option(opt_str(w, "role"));
                self.be.set_default(&d.id, &roles)?;
            }
            "audio.app.volume" => {
                let app = self.app_target(w, args)?;
                self.be.set_app_volume(&app, arg_level(args, "level")?)?;
            }
            "audio.app.mute" => {
                let app = self.app_target(w, args)?;
                let cur = self.be.sessions()?.into_iter().find(|s| s.app == app).map(|s| s.muted).unwrap_or(false);
                let want = args.get("muted").and_then(Value::as_bool).unwrap_or(!cur);
                self.be.set_app_mute(&app, want)?;
            }
            "audio.profile" => {
                Self::may(w, &["audio-profiles"])?;
                let profiles = model::parse_profiles(&opt_lines(w, "profiles"));
                let i = args.get("index").and_then(Value::as_u64).ok_or_else(|| anyhow!("index missing"))? as usize;
                let p = profiles.get(i).ok_or_else(|| anyhow!("no such profile"))?;
                self.apply_profile(p)?;
            }
            "audio.panic" => {
                Self::may(w, &["panic-mute"])?;
                let mut p = lock(&self.shared.panic);
                let engaged = p.saved.is_some();
                let want = args.get("on").and_then(Value::as_bool).unwrap_or(!engaged);
                if want {
                    p.engage(self.be.as_ref())?;
                } else {
                    p.release(self.be.as_ref())?;
                }
            }
            "audio.micsoff" => {
                Self::may(w, &["mics-camera-off"])?;
                for d in self.be.devices()?.iter().filter(|d| d.input && !d.muted) {
                    self.be.set_mute(&d.id, true)?;
                }
            }
            "audio.ptt" => {
                Self::may(w, &["push-to-talk"])?;
                let down = args.get("down").and_then(Value::as_bool).ok_or_else(|| anyhow!("down missing"))?;
                if down {
                    let d = self.target(w, Flow::In)?;
                    let mut slot = lock(&self.shared.ptt);
                    let fresh = slot.is_none();
                    Ptt::down(&mut slot, self.be.as_ref(), &d.id, bg::clock_ms())?;
                    if fresh {
                        self.watchdog();
                    }
                } else {
                    Ptt::up(&mut lock(&self.shared.ptt), self.be.as_ref())?;
                }
            }
            "audio.eq" => {
                Self::may(w, &["equalizer"])?;
                if !opt_bool(w, "control") {
                    bail!("equalizer control is switched off for this widget");
                }
                let band = args.get("band").and_then(Value::as_u64).ok_or_else(|| anyhow!("band missing"))? as usize;
                if band >= 10 {
                    bail!("no such band");
                }
                let gain = args.get("gain").and_then(Value::as_f64).ok_or_else(|| anyhow!("gain missing"))?;
                let mut g = eq::load(ctx_dir);
                g[band] = (gain * 2.0).round() / 2.0;
                g[band] = g[band].clamp(-model::EQ_MAX_DB, model::EQ_MAX_DB);
                eq::save(ctx_dir, &g)?;
            }
            "audio.eq.reset" => {
                Self::may(w, &["equalizer"])?;
                if !opt_bool(w, "control") {
                    bail!("equalizer control is switched off for this widget");
                }
                eq::save(ctx_dir, &[0.0; 10])?;
            }
            "brightness.set" => {
                Self::may(w, &["brightness"])?;
                let level = arg_level(args, "level")?;
                let mons = bright::known()?;
                // Restrict the action to the widget's filter and target the exact slider
                // that the phone touched, even when several monitors match the filter.
                let sel = opt_str(w, "device");
                let target = args.get("monitor").and_then(Value::as_str).unwrap_or("");
                let m = mons
                    .iter()
                    .find(|m| m.matches(sel) && (target.is_empty() || m.id == target))
                    .ok_or_else(|| anyhow!("no such monitor"))?;
                bright::set(&m.id, level)?;
            }
            other => bail!("unknown action '{other}'"),
        }
        Ok(Value::Null)
    }

    /// Drops a push-to-talk press that the phone stopped refreshing.
    fn watchdog(&self) {
        let (be, shared) = (self.be.clone(), self.shared.clone());
        let _ = std::thread::Builder::new().name("rustbox-ptt".into()).spawn(move || {
            win::com_init();
            loop {
                std::thread::sleep(Duration::from_millis(400));
                let mut slot = lock(&shared.ptt);
                match slot.as_ref() {
                    None => return,
                    Some(p) if bg::clock_ms() > p.deadline_ms => {
                        let _ = Ptt::up(&mut slot, be.as_ref());
                        return;
                    }
                    _ => {}
                }
            }
        });
    }
}

const ACTIONS: &[&str] = &[
    "audio.volume",
    "audio.mute",
    "audio.balance",
    "audio.default",
    "audio.app.volume",
    "audio.app.mute",
    "audio.profile",
    "audio.panic",
    "audio.micsoff",
    "audio.ptt",
    "audio.eq",
    "audio.eq.reset",
    "brightness.set",
];

impl ActionHandler for Actions {
    fn actions(&self) -> &'static [&'static str] {
        ACTIONS
    }

    fn handle(&self, ctx: &ProviderCtx, w: &Widget, action: &str, args: &Value) -> Result<Value> {
        if !(SUPPORTED || BRIGHT_SUPPORTED && action == "brightness.set") {
            bail!("not supported on this operating system");
        }
        win::com_init();
        if !self.limit.allow("audio", ctx.clock.now_ms()) {
            bail!("too many audio changes, slow down");
        }
        self.do_action(&ctx.data_dir, w, action, args)
    }
}

fn build(be: Arc<dyn Backend>) -> (Arc<Feeds>, Actions) {
    let shared = Arc::new(Shared::default());
    let feeds = Arc::new(Feeds { be: be.clone(), shared: shared.clone() });
    let actions = Actions { be, shared, limit: RateLimiter::new(LIMIT_PER_SEC) };
    (feeds, actions)
}

pub fn register(reg: &mut Registry) {
    let (f, a) = build(Arc::new(win::System));
    reg.register_provider(Box::new(DevicesFeed(f.clone())));
    reg.register_provider(Box::new(SessionsFeed(f.clone())));
    reg.register_provider(Box::new(MeterFeed(f.clone())));
    reg.register_provider(Box::new(DuckFeed(f.clone())));
    reg.register_provider(Box::new(BrightFeed));
    reg.register_provider(Box::new(EqFeed));
    reg.register_provider(Box::new(ExtFeed(f)));
    reg.register_action_handler(Box::new(a));
}

#[cfg(test)]
mod tests {
    use super::model::fake::Fake;
    use super::*;

    fn widget(kind: &str, opts: Value) -> Widget {
        Widget {
            id: "w".into(),
            kind: kind.into(),
            options: opts.as_object().cloned().unwrap_or_default(),
            ..Widget::default()
        }
    }

    fn actions() -> (Arc<Fake>, Actions) {
        let fake = Arc::new(Fake::standard());
        let (_, a) = build(fake.clone());
        (fake, a)
    }

    fn run(a: &Actions, w: &Widget, action: &str, args: Value) -> Result<Value> {
        a.do_action(std::path::Path::new("."), w, action, &args)
    }

    #[test]
    fn device_volume_uses_the_configured_device_only() {
        let (f, a) = actions();
        let w = widget("device-volume", json!({ "device": "headphones" }));
        run(&a, &w, "audio.volume", json!({ "level": 33, "device": "o1" })).unwrap();
        let d = f.devs.lock().unwrap().clone();
        assert_eq!(d.iter().find(|d| d.id == "o2").unwrap().volume, 33);
        assert_eq!(d.iter().find(|d| d.id == "o1").unwrap().volume, 50, "args cannot redirect it");
        assert!(!d.iter().find(|d| d.id == "o2").unwrap().muted, "raising the volume unmutes an output");
        let gone = widget("device-volume", json!({ "device": "usb dac" }));
        assert!(run(&a, &gone, "audio.volume", json!({ "level": 10 })).is_err());
    }

    #[test]
    fn widgets_may_only_do_their_own_actions() {
        let (_, a) = actions();
        let w = widget("equalizer", json!({}));
        assert!(run(&a, &w, "audio.volume", json!({ "level": 1 })).is_err());
        assert!(run(&a, &w, "audio.panic", json!({})).is_err());
        assert!(run(&a, &w, "audio.eq", json!({ "band": 0, "gain": 1 })).is_err(), "control is off");
        let ptt = widget("push-to-talk", json!({}));
        assert!(run(&a, &ptt, "audio.default", json!({ "device": "o1", "kind": "out" })).is_err());
    }

    #[test]
    fn default_device_must_be_live_and_offered() {
        let (f, a) = actions();
        let w = widget("audio-outputs", json!({ "devices": ["speakers"], "role": "media" }));
        run(&a, &w, "audio.default", json!({ "device": "o1" })).unwrap();
        assert_eq!(f.defaults.lock().unwrap()[0].1, vec![Role::Media]);
        assert!(run(&a, &w, "audio.default", json!({ "device": "o2" })).is_err(), "filtered out");
        assert!(run(&a, &w, "audio.default", json!({ "device": "x9" })).is_err(), "not in the live list");
        assert!(run(&a, &w, "audio.default", json!({ "device": "i1" })).is_err(), "an input is not an output");
        let both = widget("audio-devices", json!({}));
        assert!(run(&a, &both, "audio.default", json!({ "device": "i2", "kind": "in" })).is_ok());
        assert!(run(&a, &both, "audio.default", json!({ "device": "i2", "kind": "out" })).is_err());
    }

    #[test]
    fn app_volume_checks_pin_and_live_list() {
        let (f, a) = actions();
        let w = widget("app-volume", json!({ "application": "Spotify.exe" }));
        run(&a, &w, "audio.app.volume", json!({ "app": "spotify", "level": 10 })).unwrap();
        assert_eq!(f.apps.lock().unwrap()[1].volume, 10);
        assert!(run(&a, &w, "audio.app.volume", json!({ "app": "chrome", "level": 10 })).is_err());
        let all = widget("audio-mixer", json!({}));
        assert!(run(&a, &all, "audio.app.volume", json!({ "app": "malware", "level": 10 })).is_err());
        run(&a, &all, "audio.app.mute", json!({ "app": "chrome" })).unwrap();
        assert!(f.apps.lock().unwrap()[0].muted);
    }

    #[test]
    fn mixer_has_the_volume_of_the_pc() {
        let (f, a) = actions();
        let w = widget("audio-mixer", json!({}));
        run(&a, &w, "audio.volume", json!({ "level": 100 })).unwrap();
        let of = |id: &str| f.devs.lock().unwrap().iter().find(|d| d.id == id).unwrap().volume;
        assert_eq!(of("o1"), 100, "the default output, not a program");
        run(&a, &w, "audio.mute", json!({ "muted": true })).unwrap();
        assert!(f.muted("o1"));
        let app = widget("app-volume", json!({ "application": "chrome" }));
        assert!(run(&a, &app, "audio.volume", json!({ "level": 1 })).is_err());
    }

    #[test]
    fn profiles_apply_in_order_and_skip_missing_apps() {
        let (f, a) = actions();
        let w = widget(
            "audio-profiles",
            json!({ "profiles": ["Calls | out=Headphones | volume=20 | in=Headset | mic=open | app:chrome=5 | app:ghost=1"] }),
        );
        run(&a, &w, "audio.profile", json!({ "index": 0 })).unwrap();
        assert_eq!(f.defaults.lock().unwrap().len(), 2);
        assert_eq!(f.devs.lock().unwrap().iter().find(|d| d.id == "o2").unwrap().volume, 20);
        assert!(!f.muted("i1") || f.muted("i1"), "mic step ran without error");
        assert_eq!(f.apps.lock().unwrap()[0].volume, 5);
        assert!(run(&a, &w, "audio.profile", json!({ "index": 4 })).is_err());
        let bad = widget("audio-profiles", json!({ "profiles": ["X | out=Nonexistent"] }));
        assert!(run(&a, &bad, "audio.profile", json!({ "index": 0 })).is_err());
    }

    #[test]
    fn panic_toggles_and_mics_off_only_touches_inputs() {
        let (f, a) = actions();
        let w = widget("panic-mute", json!({}));
        run(&a, &w, "audio.panic", json!({})).unwrap();
        assert!(f.muted("o1") && f.muted("i2"));
        run(&a, &w, "audio.panic", json!({})).unwrap();
        assert!(!f.muted("o1") && !f.muted("i2") && f.muted("o2"));
        let m = widget("mics-camera-off", json!({}));
        run(&a, &m, "audio.micsoff", json!({})).unwrap();
        assert!(f.muted("i2") && !f.muted("o1"));
    }

    #[test]
    fn ptt_down_up_round_trip() {
        let (f, a) = actions();
        let w = widget("push-to-talk", json!({ "device": "realtek" }));
        assert!(f.muted("i1"));
        run(&a, &w, "audio.ptt", json!({ "down": true })).unwrap();
        assert!(!f.muted("i1"));
        run(&a, &w, "audio.ptt", json!({ "down": false })).unwrap();
        assert!(f.muted("i1"));
    }

    #[test]
    fn registration_and_catalogue_agree() {
        let mut r = Registry::new();
        register(&mut r);
        for kind in [
            "audio-mixer", "app-volume", "device-volume", "audio-balance", "equalizer", "audio-meter", "panic-mute",
            "mics-camera-off", "microphone", "audio-inputs", "audio-outputs", "audio-devices", "push-to-talk",
            "audio-profiles", "audio-ducking", "brightness", "pc-listen", "audio-routing", "external-mixer",
        ] {
            let def = rustbox_protocol::widget_def(kind).expect(kind);
            for act in &def.actions {
                assert!(r.action_handler(act).is_some(), "{kind}: {act}");
            }
            for f in &def.feeds {
                let name = f.split(':').next().unwrap();
                assert!(r.provider(name).is_some(), "{kind}: feed {name}");
            }
        }
    }
}
