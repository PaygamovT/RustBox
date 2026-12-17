//! OBS Studio through obs-websocket 5 (feed `obs:<url>|<password secret>`, action `obs.control`).
//!
//! Every sample opens a short connection (Hello -> Identify -> a few requests -> close): OBS handles
//! that fine on the local machine and nothing stays open while no phone watches.

use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::ws::{base64, WsClient};
use crate::platform::{ActionHandler, Provider, ProviderCtx};

const TIMEOUT: Duration = Duration::from_secs(4);
pub const DEFAULT_URL: &str = "ws://127.0.0.1:4455";

pub struct ObsFeed;
pub struct ObsActions;

/// obs-websocket 5 authentication answer.
pub fn auth_answer(password: &str, salt: &str, challenge: &str) -> String {
    let secret = base64(&Sha256::digest(format!("{password}{salt}").as_bytes()));
    base64(&Sha256::digest(format!("{secret}{challenge}").as_bytes()))
}

/// A connected, identified session.
pub struct Obs {
    ws: WsClient,
    n: u32,
    pub version: String,
}

impl Obs {
    pub fn connect(url: &str, password: Option<&str>) -> Result<Obs> {
        let mut ws = WsClient::connect(url, "obswebsocket.json", TIMEOUT)
            .map_err(|e| anyhow!("OBS is not running or its WebSocket server is off ({e})"))?;
        let hello: Value = serde_json::from_str(&ws.recv_text(TIMEOUT)?).context("bad hello from OBS")?;
        let version = hello["d"]["obsWebSocketVersion"].as_str().unwrap_or("").to_string();
        let mut identify = json!({ "rpcVersion": 1, "eventSubscriptions": 0 });
        if let Some(auth) = hello["d"].get("authentication").filter(|a| a.is_object()) {
            let Some(pw) = password.filter(|p| !p.is_empty()) else {
                bail!("OBS asks for a password: store it as the secret named in the widget");
            };
            identify["authentication"] = json!(auth_answer(
                pw,
                auth["salt"].as_str().unwrap_or(""),
                auth["challenge"].as_str().unwrap_or("")
            ));
        }
        ws.send_text(&json!({ "op": 1, "d": identify }).to_string())?;
        let reply: Value = serde_json::from_str(&ws.recv_text(TIMEOUT).context("OBS did not answer the login")?)
            .context("bad answer from OBS")?;
        if reply["op"] != 2 {
            bail!("OBS rejected the password");
        }
        Ok(Obs { ws, n: 0, version })
    }

    /// One request; returns `responseData` (an empty object when there is none).
    pub fn request(&mut self, kind: &str, data: Option<Value>) -> Result<Value> {
        self.n += 1;
        let id = format!("rb{}", self.n);
        let mut d = json!({ "requestType": kind, "requestId": id });
        if let Some(data) = data {
            d["requestData"] = data;
        }
        self.ws.send_text(&json!({ "op": 6, "d": d }).to_string())?;
        loop {
            let msg: Value = serde_json::from_str(&self.ws.recv_text(TIMEOUT).context("OBS did not answer")?)?;
            if msg["op"] != 7 || msg["d"]["requestId"] != json!(id) {
                continue;
            }
            if msg["d"]["requestStatus"]["result"].as_bool() == Some(true) {
                return Ok(msg["d"].get("responseData").cloned().unwrap_or_else(|| json!({})));
            }
            bail!(
                "{}",
                msg["d"]["requestStatus"]["comment"].as_str().unwrap_or("OBS refused the request")
            );
        }
    }

    pub fn scenes(&mut self) -> Result<(Option<String>, Vec<String>)> {
        let sc = self.request("GetSceneList", None)?;
        let mut names: Vec<String> = sc["scenes"]
            .as_array()
            .map(|a| a.iter().filter_map(|s| s["sceneName"].as_str().map(String::from)).collect())
            .unwrap_or_default();
        names.reverse(); // OBS lists scenes bottom-up
        Ok((sc["currentProgramSceneName"].as_str().map(String::from), names))
    }

    fn mic(&mut self) -> Option<String> {
        self.request("GetSpecialInputs", None)
            .ok()
            .and_then(|v| v["mic1"].as_str().map(String::from))
    }

    pub fn close(mut self) {
        self.ws.close();
    }
}

/// `<url>|<password secret name>` feed parameter.
pub fn split_param(param: &str) -> (String, String) {
    match param.rsplit_once('|') {
        Some((u, p)) => (u.to_string(), p.to_string()),
        None => (param.to_string(), String::new()),
    }
}

fn read_status(url: &str, password: Option<&str>) -> Result<Value> {
    let mut o = Obs::connect(url, password)?;
    let stream = o.request("GetStreamStatus", None)?;
    let record = o.request("GetRecordStatus", None)?;
    let (scene, scenes) = o.scenes()?;
    let mic = o.mic().map(|name| {
        let muted = o
            .request("GetInputMute", Some(json!({ "inputName": name })))
            .ok()
            .and_then(|v| v["inputMuted"].as_bool());
        json!({ "name": name, "muted": muted })
    });
    let version = o.version.clone();
    o.close();
    Ok(json!({
        "connected": true, "error": null, "version": version,
        "streaming": stream["outputActive"].as_bool().unwrap_or(false),
        "stream_ms": stream["outputDuration"].as_u64().unwrap_or(0),
        "recording": record["outputActive"].as_bool().unwrap_or(false),
        "paused": record["outputPaused"].as_bool().unwrap_or(false),
        "record_ms": record["outputDuration"].as_u64().unwrap_or(0),
        "scene": scene, "scenes": scenes, "mic": mic,
    }))
}

impl Provider for ObsFeed {
    fn name(&self) -> &'static str {
        "obs"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(2)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let (url, secret) = split_param(param.unwrap_or(""));
        let pw = (!secret.is_empty()).then(|| ctx.secrets.get(&secret)).flatten();
        Ok(match read_status(&url, pw.as_deref()) {
            Ok(v) => v,
            Err(e) => json!({ "connected": false, "error": ctx.secrets.redact(&format!("{e}")) }),
        })
    }
}

impl ActionHandler for ObsActions {
    fn actions(&self) -> &'static [&'static str] {
        &["obs.control"]
    }
    fn handle(&self, ctx: &ProviderCtx, widget: &Widget, _action: &str, args: &Value) -> Result<Value> {
        if widget.kind != "obs" {
            bail!("not an OBS widget");
        }
        if widget.options.get("control").and_then(Value::as_bool) == Some(false) {
            bail!("controlling OBS is turned off in the widget's settings");
        }
        let url = widget
            .options
            .get("url")
            .and_then(Value::as_str)
            .filter(|u| !u.is_empty())
            .unwrap_or(DEFAULT_URL);
        let secret = widget.options.get("password").and_then(Value::as_str).unwrap_or("");
        let pw = (!secret.is_empty()).then(|| ctx.secrets.get(secret)).flatten();
        let mut o = Obs::connect(url, pw.as_deref()).map_err(|e| anyhow!("{}", ctx.secrets.redact(&format!("{e}"))))?;
        let res = (|| -> Result<()> {
            match args["op"].as_str().unwrap_or("") {
                "record" => o.request("ToggleRecord", None).map(|_| ()),
                "pause" => o.request("ToggleRecordPause", None).map(|_| ()),
                "stream" => o.request("ToggleStream", None).map(|_| ()),
                "mic" => {
                    let name = o.mic().ok_or_else(|| anyhow!("OBS has no microphone input"))?;
                    o.request("ToggleInputMute", Some(json!({ "inputName": name }))).map(|_| ())
                }
                "scene" => {
                    let want = args["scene"].as_str().unwrap_or("");
                    let (_, scenes) = o.scenes()?;
                    if !scenes.iter().any(|s| s == want) {
                        bail!("unknown scene");
                    }
                    o.request("SetCurrentProgramScene", Some(json!({ "sceneName": want }))).map(|_| ())
                }
                _ => bail!("unknown OBS operation"),
            }
        })();
        o.close();
        res.map(|_| Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{HttpClient, MemSecretStore, SecretStore, WidgetDataStore};
    use crate::server::ManualClock;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};

    /// Fake obs-websocket server. `log` records the request types it served.
    fn stub(password: Option<&'static str>, log: Arc<Mutex<Vec<String>>>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(s) = s else { break };
                let log = log.clone();
                std::thread::spawn(move || serve(s, password, log));
            }
        });
        format!("ws://{addr}")
    }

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
        } else {
            f.push(126);
            f.extend_from_slice(&(b.len() as u16).to_be_bytes());
        }
        f.extend_from_slice(b);
        let _ = s.write_all(&f);
    }

    fn serve(mut s: TcpStream, password: Option<&'static str>, log: Arc<Mutex<Vec<String>>>) {
        let mut head = Vec::new();
        let mut one = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if s.read(&mut one).unwrap_or(0) == 0 {
                return;
            }
            head.push(one[0]);
        }
        let text = String::from_utf8_lossy(&head).to_string();
        let key = text
            .lines()
            .find_map(|l| l.strip_prefix("Sec-WebSocket-Key:"))
            .unwrap()
            .trim()
            .to_string();
        let resp = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\nSec-WebSocket-Protocol: obswebsocket.json\r\n\r\n",
            super::super::ws::accept_key(&key)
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
                return; // OBS closes the socket on a wrong password
            }
        }
        write_frame(&mut s, &json!({ "op": 2, "d": { "negotiatedRpcVersion": 1 } }).to_string());
        while let Some(m) = read_frame(&mut s) {
            let m: Value = serde_json::from_str(&m).unwrap();
            let kind = m["d"]["requestType"].as_str().unwrap().to_string();
            log.lock().unwrap().push(format!("{kind} {}", m["d"]["requestData"]));
            let data = match kind.as_str() {
                "GetStreamStatus" => json!({ "outputActive": false, "outputDuration": 0 }),
                "GetRecordStatus" => json!({ "outputActive": true, "outputPaused": false, "outputDuration": 61000 }),
                "GetSceneList" => json!({ "currentProgramSceneName": "Game",
                    "scenes": [ { "sceneName": "Chat" }, { "sceneName": "Game" } ] }),
                "GetSpecialInputs" => json!({ "mic1": "Mic/Aux" }),
                "GetInputMute" => json!({ "inputMuted": true }),
                _ => json!({}),
            };
            let r = json!({ "op": 7, "d": { "requestType": kind, "requestId": m["d"]["requestId"],
                "requestStatus": { "result": true, "code": 100 }, "responseData": data } });
            write_frame(&mut s, &r.to_string());
        }
    }

    fn ctx(secrets: Arc<MemSecretStore>) -> ProviderCtx {
        let dir = std::env::temp_dir();
        ProviderCtx {
            secrets,
            data_dir: dir.clone(),
            widget_data: Arc::new(WidgetDataStore::open(dir.join("rb-obs-test")).unwrap()),
            http: HttpClient::default(),
            clock: Arc::new(ManualClock::new(1)),
        }
    }

    fn widget(url: &str, extra: Value) -> Widget {
        let mut options = json!({ "url": url, "password": "obs_password" });
        options.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        Widget { id: "w1".into(), kind: "obs".into(), x: 0, y: 0, w: 4, h: 4, options: options.as_object().unwrap().clone() }
    }

    #[test]
    fn auth_answer_matches_the_documented_algorithm() {
        // secret = b64(sha256(pw+salt)); auth = b64(sha256(secret+challenge))
        let a = auth_answer("pw", "salt", "chal");
        assert_eq!(a.len(), 44);
        assert_eq!(a, auth_answer("pw", "salt", "chal"));
        assert_ne!(a, auth_answer("pw2", "salt", "chal"));
    }

    #[test]
    fn feed_reads_status_scenes_and_mic() {
        let url = stub(None, Arc::default());
        let c = ctx(Arc::new(MemSecretStore::new()));
        let v = ObsFeed.sample(&c, Some(&format!("{url}|obs_password"))).unwrap();
        assert_eq!(v["connected"], true);
        assert_eq!(v["recording"], true);
        assert_eq!(v["streaming"], false);
        assert_eq!(v["record_ms"], 61000);
        assert_eq!(v["scene"], "Game");
        assert_eq!(v["scenes"], json!(["Game", "Chat"]));
        assert_eq!(v["mic"]["muted"], true);
    }

    #[test]
    fn password_is_read_from_the_secret_store() {
        let url = stub(Some("hunter2"), Arc::default());
        let secrets = Arc::new(MemSecretStore::new());
        let c = ctx(secrets.clone());
        let p = format!("{url}|obs_password");
        let v = ObsFeed.sample(&c, Some(&p)).unwrap();
        assert_eq!(v["connected"], false);
        assert!(v["error"].as_str().unwrap().contains("password"));
        secrets.set("obs_password", Some("hunter2".into())).unwrap();
        assert_eq!(ObsFeed.sample(&c, Some(&p)).unwrap()["connected"], true);
        // wrong password: rejected and the secret never shows up in the error
        secrets.set("obs_password", Some("wrongpw".into())).unwrap();
        let v = ObsFeed.sample(&c, Some(&p)).unwrap();
        assert_eq!(v["connected"], false);
        assert!(!v["error"].as_str().unwrap().contains("wrongpw"));
    }

    #[test]
    fn unreachable_obs_is_a_state_not_an_error() {
        let c = ctx(Arc::new(MemSecretStore::new()));
        let v = ObsFeed.sample(&c, Some("ws://127.0.0.1:1|obs_password")).unwrap();
        assert_eq!(v["connected"], false);
        assert!(v["error"].as_str().unwrap().contains("not running"));
    }

    #[test]
    fn control_is_validated_against_the_widget() {
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let url = stub(None, log.clone());
        let c = ctx(Arc::new(MemSecretStore::new()));
        // control off -> nothing is even connected
        let off = widget(&url, json!({ "control": false }));
        assert!(ObsActions.handle(&c, &off, "obs.control", &json!({ "op": "record" })).is_err());
        assert!(log.lock().unwrap().is_empty());
        let on = widget(&url, json!({ "control": true }));
        ObsActions.handle(&c, &on, "obs.control", &json!({ "op": "record" })).unwrap();
        ObsActions.handle(&c, &on, "obs.control", &json!({ "op": "scene", "scene": "Chat" })).unwrap();
        assert!(ObsActions.handle(&c, &on, "obs.control", &json!({ "op": "scene", "scene": "Nope" })).is_err());
        assert!(ObsActions.handle(&c, &on, "obs.control", &json!({ "op": "format-disk" })).is_err());
        ObsActions.handle(&c, &on, "obs.control", &json!({ "op": "mic" })).unwrap();
        let l = log.lock().unwrap().clone();
        assert!(l.iter().any(|x| x.starts_with("ToggleRecord")));
        assert!(l.iter().any(|x| x.contains("SetCurrentProgramScene") && x.contains("Chat")));
        assert!(!l.iter().any(|x| x.contains("Nope") && x.starts_with("SetCurrent")));
        assert!(l.iter().any(|x| x.starts_with("ToggleInputMute") && x.contains("Mic/Aux")));
    }
}
