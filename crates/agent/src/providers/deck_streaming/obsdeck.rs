//! The `obs-*` Control Deck widgets on top of the obs-websocket 5 client of `computer_apps::obs`.
//!
//! Feed `obsdeck:<url>|<password secret>|<section>` (2 s; `section` is one of [`SECTIONS`] and picks
//! which requests are made), action `obsdeck.control`. Every sample / action opens a short connection.
//!
//! Safety: control needs the widget's own `control` option (read from the *current* config), the
//! operation must belong to the widget type, input / scene / transition names and scene-item ids
//! are checked against OBS's live lists, volumes and durations are clamped, going live needs an
//! explicit `confirm`, the password only comes from the secret store.

use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use crate::platform::{ActionHandler, Provider, ProviderCtx};
use crate::providers::computer_apps::obs::{Obs, DEFAULT_URL};

pub const SECTIONS: &[&str] = &["mixer", "scenes", "sources", "recording", "replay", "transition", "camera"];
const MAX_INPUTS: usize = 16;
const MAX_SOURCES: usize = 40;
/// The mixer fader covers -60 dB .. 0 dB; the lowest position is silence.
const FADER_MIN_DB: f64 = -60.0;

pub struct ObsDeckFeed;
pub struct ObsDeckActions;

/// Fader position 0..1 -> dB (`-100` = silent).
pub fn level_to_db(level: f64) -> f64 {
    let l = level.clamp(0.0, 1.0);
    if l < 0.01 {
        -100.0
    } else {
        FADER_MIN_DB + (-FADER_MIN_DB) * l
    }
}

/// `(url, password secret, section)` of a feed parameter.
pub fn split_param(param: &str) -> (String, String, String) {
    let mut it = param.rsplitn(3, '|');
    let section = it.next().unwrap_or("").to_string();
    let secret = it.next().unwrap_or("").to_string();
    let url = it.next().unwrap_or("").to_string();
    (url, secret, section)
}

fn url_or_default(u: &str) -> &str {
    if u.is_empty() {
        DEFAULT_URL
    } else {
        u
    }
}

fn names(v: &Value, list: &str, key: &str) -> Vec<String> {
    v[list].as_array().map(|a| a.iter().filter_map(|x| x[key].as_str().map(String::from)).collect()).unwrap_or_default()
}

/// Audio inputs: name, volume in dB, muted. Inputs without audio (OBS answers an error) are skipped.
fn read_inputs(o: &mut Obs) -> Result<Vec<Value>> {
    let list = o.request("GetInputList", None)?;
    let mut out = Vec::new();
    for name in names(&list, "inputs", "inputName").into_iter().take(MAX_INPUTS) {
        let Ok(m) = o.request("GetInputMute", Some(json!({ "inputName": name }))) else { continue };
        let db = o.request("GetInputVolume", Some(json!({ "inputName": name }))).ok().and_then(|v| v["inputVolumeDb"].as_f64());
        out.push(json!({ "name": name, "muted": m["inputMuted"].as_bool(), "db": db }));
    }
    Ok(out)
}

fn current_scene(o: &mut Obs) -> Result<String> {
    let v = o.request("GetCurrentProgramScene", None)?;
    v["currentProgramSceneName"].as_str().map(String::from).ok_or_else(|| anyhow!("OBS has no current scene"))
}

/// Scene items of the current program scene: `(scene, [{id, name, enabled}])`.
fn read_items(o: &mut Obs) -> Result<(String, Vec<Value>)> {
    let scene = current_scene(o)?;
    let v = o.request("GetSceneItemList", Some(json!({ "sceneName": scene })))?;
    let items = v["sceneItems"]
        .as_array()
        .map(|a| {
            a.iter()
                .rev() // OBS lists bottom-up; the top layer first reads better
                .filter_map(|i| Some(json!({ "id": i["sceneItemId"].as_u64()?, "name": i["sourceName"].as_str()?, "enabled": i["sceneItemEnabled"].as_bool().unwrap_or(true) })))
                .take(MAX_SOURCES)
                .collect()
        })
        .unwrap_or_default();
    Ok((scene, items))
}

fn output(o: &mut Obs, kind: &str) -> Option<Value> {
    o.request(kind, None).ok()
}

fn read_section(o: &mut Obs, section: &str) -> Result<Value> {
    Ok(match section {
        "mixer" => json!({ "inputs": read_inputs(o)? }),
        "scenes" => {
            let (scene, scenes) = o.scenes()?;
            json!({ "scene": scene, "scenes": scenes })
        }
        "sources" => {
            let (scene, items) = read_items(o)?;
            json!({ "scene": scene, "sources": items })
        }
        "recording" => {
            let s = o.request("GetStreamStatus", None)?;
            let r = o.request("GetRecordStatus", None)?;
            json!({
                "streaming": s["outputActive"].as_bool().unwrap_or(false), "stream_ms": s["outputDuration"].as_u64().unwrap_or(0),
                "recording": r["outputActive"].as_bool().unwrap_or(false), "paused": r["outputPaused"].as_bool().unwrap_or(false),
                "record_ms": r["outputDuration"].as_u64().unwrap_or(0),
            })
        }
        "replay" => match output(o, "GetReplayBufferStatus") {
            Some(v) => json!({ "available": true, "active": v["outputActive"].as_bool().unwrap_or(false) }),
            None => json!({ "available": false, "active": false }),
        },
        "camera" => match output(o, "GetVirtualCamStatus") {
            Some(v) => json!({ "available": true, "active": v["outputActive"].as_bool().unwrap_or(false) }),
            None => json!({ "available": false, "active": false }),
        },
        "transition" => {
            let l = o.request("GetSceneTransitionList", None)?;
            let cur = output(o, "GetCurrentSceneTransition");
            json!({
                "transitions": names(&l, "transitions", "transitionName"),
                "transition": l["currentSceneTransitionName"],
                "duration": cur.as_ref().and_then(|c| c["transitionDuration"].as_u64()),
                "fixed": cur.as_ref().and_then(|c| c["transitionFixed"].as_bool()).unwrap_or(false),
            })
        }
        _ => bail!("unknown OBS section"),
    })
}

fn connect(ctx: &ProviderCtx, url: &str, secret: &str) -> Result<Obs> {
    let pw = (!secret.is_empty()).then(|| ctx.secrets.get(secret)).flatten();
    Obs::connect(url_or_default(url), pw.as_deref()).map_err(|e| anyhow!("{}", ctx.secrets.redact(&format!("{e}"))))
}

impl Provider for ObsDeckFeed {
    fn name(&self) -> &'static str {
        "obsdeck"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(2)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let (url, secret, section) = split_param(param.unwrap_or(""));
        if !SECTIONS.contains(&section.as_str()) {
            bail!("unknown OBS section");
        }
        let mut o = match connect(ctx, &url, &secret) {
            Ok(o) => o,
            Err(e) => return Ok(json!({ "connected": false, "error": format!("{e}") })),
        };
        let res = read_section(&mut o, &section);
        let version = o.version.clone();
        o.close();
        match res {
            Ok(mut v) => {
                v["connected"] = json!(true);
                v["error"] = Value::Null;
                v["version"] = json!(version);
                Ok(v)
            }
            Err(e) => Ok(json!({ "connected": false, "error": ctx.secrets.redact(&format!("{e}")) })),
        }
    }
}

/// The operations each widget type may ask for.
pub fn ops_for(kind: &str) -> &'static [&'static str] {
    match kind {
        "obs-mixer" => &["mute", "volume"],
        "obs-scenes" => &["scene"],
        "obs-sources" => &["source"],
        "obs-recording" => &["record", "pause", "stream"],
        "obs-replay" => &["replay", "save"],
        "obs-transition" => &["transition", "duration"],
        "obs-camera" => &["camera"],
        _ => &[],
    }
}

fn apply(o: &mut Obs, op: &str, args: &Value) -> Result<()> {
    match op {
        "mute" => {
            let want = args["input"].as_str().unwrap_or("");
            let list = o.request("GetInputList", None)?;
            if !names(&list, "inputs", "inputName").iter().any(|n| n == want) {
                bail!("unknown audio input");
            }
            match args["muted"].as_bool() {
                Some(m) => o.request("SetInputMute", Some(json!({ "inputName": want, "inputMuted": m }))),
                None => o.request("ToggleInputMute", Some(json!({ "inputName": want }))),
            }
            .map(|_| ())
        }
        "volume" => {
            let want = args["input"].as_str().unwrap_or("");
            let level = args["level"].as_f64().filter(|l| l.is_finite()).ok_or_else(|| anyhow!("the volume needs a level between 0 and 1"))?;
            let list = o.request("GetInputList", None)?;
            if !names(&list, "inputs", "inputName").iter().any(|n| n == want) {
                bail!("unknown audio input");
            }
            o.request("SetInputVolume", Some(json!({ "inputName": want, "inputVolumeDb": level_to_db(level) }))).map(|_| ())
        }
        "scene" => {
            let want = args["scene"].as_str().unwrap_or("");
            let (_, scenes) = o.scenes()?;
            if !scenes.iter().any(|s| s == want) {
                bail!("unknown scene");
            }
            o.request("SetCurrentProgramScene", Some(json!({ "sceneName": want }))).map(|_| ())
        }
        "source" => {
            let id = args["id"].as_u64().ok_or_else(|| anyhow!("unknown source"))?;
            let enabled = args["enabled"].as_bool().ok_or_else(|| anyhow!("say whether the source should be shown"))?;
            let (scene, items) = read_items(o)?;
            if !items.iter().any(|i| i["id"].as_u64() == Some(id)) {
                bail!("that source is not in the current scene");
            }
            o.request("SetSceneItemEnabled", Some(json!({ "sceneName": scene, "sceneItemId": id, "sceneItemEnabled": enabled }))).map(|_| ())
        }
        "record" => o.request("ToggleRecord", None).map(|_| ()),
        "pause" => o.request("ToggleRecordPause", None).map(|_| ()),
        "stream" => {
            let live = o.request("GetStreamStatus", None)?["outputActive"].as_bool().unwrap_or(false);
            if !live && args["confirm"].as_bool() != Some(true) {
                bail!("going live needs a second tap to confirm");
            }
            o.request("ToggleStream", None).map(|_| ())
        }
        "replay" => o.request("ToggleReplayBuffer", None).map(|_| ()),
        "save" => o.request("SaveReplayBuffer", None).map(|_| ()),
        "camera" => o.request("ToggleVirtualCam", None).map(|_| ()),
        "transition" => {
            let want = args["name"].as_str().unwrap_or("");
            let l = o.request("GetSceneTransitionList", None)?;
            if !names(&l, "transitions", "transitionName").iter().any(|n| n == want) {
                bail!("unknown transition");
            }
            o.request("SetCurrentSceneTransition", Some(json!({ "transitionName": want }))).map(|_| ())
        }
        "duration" => {
            let ms = args["ms"].as_f64().filter(|m| m.is_finite()).ok_or_else(|| anyhow!("the duration needs milliseconds"))?;
            let ms = (ms.round() as i64).clamp(50, 20_000);
            o.request("SetCurrentSceneTransitionDuration", Some(json!({ "transitionDuration": ms }))).map(|_| ())
        }
        _ => bail!("unknown OBS operation"),
    }
}

impl ActionHandler for ObsDeckActions {
    fn actions(&self) -> &'static [&'static str] {
        &["obsdeck.control"]
    }
    fn handle(&self, ctx: &ProviderCtx, w: &Widget, _action: &str, args: &Value) -> Result<Value> {
        let op = args["op"].as_str().unwrap_or("");
        if !ops_for(&w.kind).contains(&op) {
            bail!("this widget cannot do that");
        }
        if w.options.get("control").and_then(Value::as_bool) != Some(true) {
            bail!("controlling OBS is turned off in the widget's settings");
        }
        let url = w.options.get("url").and_then(Value::as_str).unwrap_or("");
        let secret = w.options.get("password").and_then(Value::as_str).unwrap_or("");
        let mut o = connect(ctx, url, secret)?;
        let res = apply(&mut o, op, args).map_err(|e| anyhow!("{}", ctx.secrets.redact(&format!("{e}"))));
        o.close();
        res.map(|_| Value::Null)
    }
}

#[cfg(test)]
pub mod stub {
    //! A fake obs-websocket 5 server that answers from a table and logs every request.
    use super::*;
    use crate::providers::computer_apps::obs::auth_answer;
    use crate::providers::computer_apps::ws::accept_key;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};

    pub type Log = Arc<Mutex<Vec<String>>>;

    fn read_frame(s: &mut TcpStream) -> Option<String> {
        let mut h = [0u8; 2];
        s.read_exact(&mut h).ok()?;
        let mut len = (h[1] & 0x7F) as usize;
        if len == 126 {
            let mut b = [0u8; 2];
            s.read_exact(&mut b).ok()?;
            len = u16::from_be_bytes(b) as usize;
        }
        let mut mask = [0u8; 4];
        s.read_exact(&mut mask).ok()?;
        let mut p = vec![0u8; len];
        s.read_exact(&mut p).ok()?;
        for (i, b) in p.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
        if h[0] & 0x0F == 8 {
            return None;
        }
        Some(String::from_utf8_lossy(&p).to_string())
    }

    fn write_frame(s: &mut TcpStream, text: &str) {
        let b = text.as_bytes();
        let mut f = vec![0x81];
        if b.len() < 126 {
            f.push(b.len() as u8);
        } else if b.len() < 65536 {
            f.push(126);
            f.extend_from_slice(&(b.len() as u16).to_be_bytes());
        } else {
            f.push(127);
            f.extend_from_slice(&(b.len() as u64).to_be_bytes());
        }
        f.extend_from_slice(b);
        let _ = s.write_all(&f);
    }

    /// Default answers: 2 scenes, 2 audio inputs, 2 scene items, replay buffer off, virtual camera off.
    pub fn answer(kind: &str, data: &Value) -> Option<Value> {
        Some(match kind {
            "GetStreamStatus" => json!({ "outputActive": false, "outputDuration": 0 }),
            "GetRecordStatus" => json!({ "outputActive": true, "outputPaused": false, "outputDuration": 61000 }),
            "GetSceneList" => json!({ "currentProgramSceneName": "Game", "scenes": [ { "sceneName": "Chat" }, { "sceneName": "Game" } ] }),
            "GetCurrentProgramScene" => json!({ "currentProgramSceneName": "Game" }),
            "GetSceneItemList" => json!({ "sceneItems": [ { "sceneItemId": 1, "sourceName": "Webcam", "sceneItemEnabled": true }, { "sceneItemId": 2, "sourceName": "Capture", "sceneItemEnabled": false } ] }),
            "GetInputList" => json!({ "inputs": [ { "inputName": "Mic/Aux" }, { "inputName": "Desktop Audio" }, { "inputName": "Color Source" } ] }),
            "GetInputMute" => {
                if data["inputName"] == "Color Source" {
                    return None;
                }
                json!({ "inputMuted": data["inputName"] == "Mic/Aux" })
            }
            "GetInputVolume" => json!({ "inputVolumeDb": -12.5, "inputVolumeMul": 0.24 }),
            "GetReplayBufferStatus" => json!({ "outputActive": false }),
            "GetVirtualCamStatus" => json!({ "outputActive": true }),
            "GetSceneTransitionList" => json!({ "currentSceneTransitionName": "Fade", "transitions": [ { "transitionName": "Cut" }, { "transitionName": "Fade" } ] }),
            "GetCurrentSceneTransition" => json!({ "transitionName": "Fade", "transitionDuration": 300, "transitionFixed": false }),
            _ => json!({}),
        })
    }

    fn serve(mut s: TcpStream, password: Option<&'static str>, log: Log, table: fn(&str, &Value) -> Option<Value>) {
        let mut head = Vec::new();
        let mut one = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if s.read(&mut one).unwrap_or(0) == 0 {
                return;
            }
            head.push(one[0]);
        }
        let text = String::from_utf8_lossy(&head).to_string();
        let key = text.lines().find_map(|l| l.strip_prefix("Sec-WebSocket-Key:")).unwrap().trim().to_string();
        let resp = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\nSec-WebSocket-Protocol: obswebsocket.json\r\n\r\n",
            accept_key(&key)
        );
        s.write_all(resp.as_bytes()).unwrap();
        let mut hello = json!({ "op": 0, "d": { "obsWebSocketVersion": "5.5.0", "rpcVersion": 1 } });
        if password.is_some() {
            hello["d"]["authentication"] = json!({ "challenge": "CHAL", "salt": "SALT" });
        }
        write_frame(&mut s, &hello.to_string());
        let Some(ident) = read_frame(&mut s) else { return };
        let ident: Value = serde_json::from_str(&ident).unwrap();
        if let Some(pw) = password {
            if ident["d"]["authentication"] != json!(auth_answer(pw, "SALT", "CHAL")) {
                return;
            }
        }
        write_frame(&mut s, &json!({ "op": 2, "d": { "negotiatedRpcVersion": 1 } }).to_string());
        while let Some(m) = read_frame(&mut s) {
            let m: Value = serde_json::from_str(&m).unwrap();
            let kind = m["d"]["requestType"].as_str().unwrap().to_string();
            let data = m["d"].get("requestData").cloned().unwrap_or(Value::Null);
            log.lock().unwrap().push(format!("{kind} {data}"));
            let status = match table(&kind, &data) {
                Some(d) => json!({ "requestStatus": { "result": true, "code": 100 }, "responseData": d }),
                None => json!({ "requestStatus": { "result": false, "code": 604, "comment": "not available" } }),
            };
            let mut d = json!({ "requestType": kind, "requestId": m["d"]["requestId"] });
            d.as_object_mut().unwrap().extend(status.as_object().unwrap().clone());
            write_frame(&mut s, &json!({ "op": 7, "d": d }).to_string());
        }
    }

    /// Start the stub on a free port; returns `ws://addr`.
    pub fn start(password: Option<&'static str>, log: Log) -> String {
        start_with(password, log, answer)
    }

    pub fn start_with(password: Option<&'static str>, log: Log, table: fn(&str, &Value) -> Option<Value>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(s) = s else { break };
                let log = log.clone();
                std::thread::spawn(move || serve(s, password, log, table));
            }
        });
        format!("ws://{addr}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{HttpClient, MemSecretStore, SecretStore, WidgetDataStore};
    use crate::server::ManualClock;
    use std::sync::Arc;

    fn ctx(secrets: Arc<MemSecretStore>) -> ProviderCtx {
        let dir = std::env::temp_dir();
        ProviderCtx {
            secrets,
            data_dir: dir.clone(),
            widget_data: Arc::new(WidgetDataStore::open(dir.join("rb-obsdeck-test")).unwrap()),
            http: HttpClient::default(),
            clock: Arc::new(ManualClock::new(1)),
        }
    }

    fn widget(kind: &str, url: &str, control: bool) -> Widget {
        let o = json!({ "url": url, "password": "obs_password", "control": control });
        Widget { id: "w".into(), kind: kind.into(), x: 0, y: 0, w: 6, h: 4, options: o.as_object().unwrap().clone() }
    }

    fn sample(c: &ProviderCtx, url: &str, section: &str) -> Value {
        ObsDeckFeed.sample(c, Some(&format!("{url}|obs_password|{section}"))).unwrap()
    }

    #[test]
    fn feed_sections_read_the_right_data() {
        let url = stub::start(None, Default::default());
        let c = ctx(Arc::new(MemSecretStore::new()));
        let m = sample(&c, &url, "mixer");
        assert_eq!(m["connected"], true);
        let inputs = m["inputs"].as_array().unwrap();
        assert_eq!(inputs.len(), 2, "the input without audio is skipped");
        assert_eq!(inputs[0]["name"], "Mic/Aux");
        assert_eq!(inputs[0]["muted"], true);
        assert_eq!(inputs[0]["db"], -12.5);
        assert_eq!(sample(&c, &url, "scenes")["scenes"], json!(["Game", "Chat"]));
        let s = sample(&c, &url, "sources");
        assert_eq!(s["scene"], "Game");
        assert_eq!(s["sources"][0]["name"], "Capture", "top layer first");
        assert_eq!(s["sources"][0]["enabled"], false);
        let r = sample(&c, &url, "recording");
        assert_eq!((r["recording"].clone(), r["record_ms"].clone(), r["streaming"].clone()), (json!(true), json!(61000), json!(false)));
        assert_eq!(sample(&c, &url, "replay")["available"], true);
        assert_eq!(sample(&c, &url, "camera")["active"], true);
        let t = sample(&c, &url, "transition");
        assert_eq!((t["transition"].clone(), t["duration"].clone(), t["transitions"].clone()), (json!("Fade"), json!(300), json!(["Cut", "Fade"])));
    }

    #[test]
    fn missing_buffer_or_camera_is_unavailable_not_an_error() {
        fn none(kind: &str, d: &Value) -> Option<Value> {
            if kind.contains("Replay") || kind.contains("VirtualCam") {
                None
            } else {
                stub::answer(kind, d)
            }
        }
        let url = stub::start_with(None, Default::default(), none);
        let c = ctx(Arc::new(MemSecretStore::new()));
        assert_eq!(sample(&c, &url, "replay")["available"], false);
        assert_eq!(sample(&c, &url, "camera")["available"], false);
        assert_eq!(sample(&c, &url, "replay")["connected"], true);
    }

    #[test]
    fn password_comes_from_the_secret_store_and_never_leaks() {
        let url = stub::start(Some("hunter2"), Default::default());
        let secrets = Arc::new(MemSecretStore::new());
        let c = ctx(secrets.clone());
        let v = sample(&c, &url, "scenes");
        assert_eq!(v["connected"], false);
        assert!(v["error"].as_str().unwrap().contains("password"));
        secrets.set("obs_password", Some("hunter2".into())).unwrap();
        assert_eq!(sample(&c, &url, "scenes")["connected"], true);
        secrets.set("obs_password", Some("wrongpw".into())).unwrap();
        let v = sample(&c, &url, "scenes");
        assert_eq!(v["connected"], false);
        assert!(!v.to_string().contains("wrongpw"));
        assert!(ObsDeckFeed.sample(&c, Some("ws://127.0.0.1:1|obs_password|nope")).is_err());
        assert!(sample(&c, "ws://127.0.0.1:1", "scenes")["error"].as_str().unwrap().contains("not running"));
    }

    #[test]
    fn control_is_checked_against_config_widget_type_and_live_names() {
        let log: stub::Log = Default::default();
        let url = stub::start(None, log.clone());
        let c = ctx(Arc::new(MemSecretStore::new()));
        let act = |kind: &str, control: bool, args: Value| ObsDeckActions.handle(&c, &widget(kind, &url, control), "obsdeck.control", &args);
        // control off: nothing is even connected
        assert!(act("obs-scenes", false, json!({ "op": "scene", "scene": "Chat" })).is_err());
        assert!(log.lock().unwrap().is_empty());
        // an op that belongs to another widget type
        assert!(act("obs-scenes", true, json!({ "op": "record" })).is_err());
        assert!(act("obs-camera", true, json!({ "op": "scene", "scene": "Chat" })).is_err());
        assert!(log.lock().unwrap().is_empty());
        // live-list validation
        assert!(act("obs-scenes", true, json!({ "op": "scene", "scene": "Nope" })).is_err());
        act("obs-scenes", true, json!({ "op": "scene", "scene": "Chat" })).unwrap();
        assert!(act("obs-mixer", true, json!({ "op": "mute", "input": "Nope" })).is_err());
        act("obs-mixer", true, json!({ "op": "mute", "input": "Mic/Aux" })).unwrap();
        act("obs-mixer", true, json!({ "op": "mute", "input": "Desktop Audio", "muted": true })).unwrap();
        act("obs-mixer", true, json!({ "op": "volume", "input": "Desktop Audio", "level": 0.5 })).unwrap();
        assert!(act("obs-mixer", true, json!({ "op": "volume", "input": "Desktop Audio" })).is_err());
        assert!(act("obs-sources", true, json!({ "op": "source", "id": 99, "enabled": true })).is_err());
        act("obs-sources", true, json!({ "op": "source", "id": 2, "enabled": true })).unwrap();
        assert!(act("obs-transition", true, json!({ "op": "transition", "name": "Zoom" })).is_err());
        act("obs-transition", true, json!({ "op": "transition", "name": "Cut" })).unwrap();
        act("obs-transition", true, json!({ "op": "duration", "ms": 999999 })).unwrap();
        act("obs-camera", true, json!({ "op": "camera" })).unwrap();
        act("obs-replay", true, json!({ "op": "replay" })).unwrap();
        act("obs-replay", true, json!({ "op": "save" })).unwrap();
        act("obs-recording", true, json!({ "op": "record" })).unwrap();
        act("obs-recording", true, json!({ "op": "pause" })).unwrap();
        let l = log.lock().unwrap().clone();
        let has = |p: &str| l.iter().any(|x| x.starts_with(p));
        assert!(l.iter().any(|x| x.starts_with("SetCurrentProgramScene") && x.contains("Chat")));
        assert!(!l.iter().any(|x| x.starts_with("SetCurrentProgramScene") && x.contains("Nope")));
        assert!(has("ToggleInputMute") && has("SetInputMute"));
        assert!(l.iter().any(|x| x.starts_with("SetInputVolume") && x.contains("-30")), "level 0.5 is -30 dB: {l:?}");
        assert!(l.iter().any(|x| x.starts_with("SetSceneItemEnabled") && x.contains("\"sceneItemId\":2") && x.contains("Game")));
        assert!(!l.iter().any(|x| x.starts_with("SetSceneItemEnabled") && x.contains("99")));
        assert!(l.iter().any(|x| x.starts_with("SetCurrentSceneTransitionDuration") && x.contains("20000")), "clamped");
        assert!(has("ToggleVirtualCam") && has("ToggleReplayBuffer") && has("SaveReplayBuffer") && has("ToggleRecord ") && has("ToggleRecordPause"));
    }

    #[test]
    fn going_live_needs_confirmation_but_stopping_does_not() {
        let log: stub::Log = Default::default();
        let url = stub::start(None, log.clone());
        let c = ctx(Arc::new(MemSecretStore::new()));
        let w = widget("obs-recording", &url, true);
        let h = |args: Value| ObsDeckActions.handle(&c, &w, "obsdeck.control", &args);
        assert!(h(json!({ "op": "stream" })).is_err());
        assert!(!log.lock().unwrap().iter().any(|x| x.starts_with("ToggleStream")));
        h(json!({ "op": "stream", "confirm": true })).unwrap();
        assert!(log.lock().unwrap().iter().any(|x| x.starts_with("ToggleStream")));
        // while live (stub variant), a stop goes through without confirm
        fn live(kind: &str, d: &Value) -> Option<Value> {
            if kind == "GetStreamStatus" {
                Some(json!({ "outputActive": true, "outputDuration": 5000 }))
            } else {
                stub::answer(kind, d)
            }
        }
        let log2: stub::Log = Default::default();
        let url2 = stub::start_with(None, log2.clone(), live);
        let w2 = widget("obs-recording", &url2, true);
        ObsDeckActions.handle(&c, &w2, "obsdeck.control", &json!({ "op": "stream" })).unwrap();
        assert!(log2.lock().unwrap().iter().any(|x| x.starts_with("ToggleStream")));
    }

    #[test]
    fn fader_maps_to_decibels() {
        assert_eq!(level_to_db(0.0), -100.0);
        assert_eq!(level_to_db(1.0), 0.0);
        assert_eq!(level_to_db(0.5), -30.0);
        assert_eq!(level_to_db(7.0), 0.0);
        assert_eq!(level_to_db(-3.0), -100.0);
    }

    #[test]
    fn param_splits_from_the_right() {
        assert_eq!(split_param("ws://h:1|pw|mixer"), ("ws://h:1".into(), "pw".into(), "mixer".into()));
        assert_eq!(split_param("ws://h:1||mixer"), ("ws://h:1".into(), "".into(), "mixer".into()));
    }
}
