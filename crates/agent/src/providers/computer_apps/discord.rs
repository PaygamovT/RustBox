//! Discord through the desktop app's local IPC (the socket rich presence uses: a named pipe on
//! Windows, a Unix socket elsewhere). Feed `discord:<client id secret>|<client secret secret>`,
//! actions `discord.control`, `discord.open`, `discord.clear`.
//!
//! The IPC needs a Discord application of your own (client id + secret) and one approval inside
//! Discord (the AUTHORIZE prompt; the tokens are then kept in the secret store under
//! `discord.tokens.<client id>`). One worker thread per credential pair keeps the connection,
//! polls the voice state every 2 s and collects notifications; it stops 20 s after the last
//! sample. Reads on the pipe cannot be interrupted on Windows, so all traffic is sequential on
//! that one thread (requests, then their answers; events that arrive in between are read on the
//! way).

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use crate::platform::{ActionHandler, HttpClient, Provider, ProviderCtx, SecretStore};

pub const TOKEN_URL: &str = "https://discord.com/api/oauth2/token";
const SCOPES: [&str; 4] = ["rpc", "rpc.notifications.read", "rpc.voice.read", "rpc.voice.write"];
const IDLE_STOP: Duration = Duration::from_secs(20);
const MAX_NOTES: usize = 20;
const MAX_FRAME: u32 = 1 << 20;

pub type Io = (Box<dyn Read + Send>, Box<dyn Write + Send>);
pub type Connector = Arc<dyn Fn() -> io::Result<Io> + Send + Sync>;

/// Connect to the first Discord IPC endpoint (`discord-ipc-0` .. `-9`).
pub fn system_connector() -> Connector {
    Arc::new(|| {
        let mut last = io::Error::new(io::ErrorKind::NotFound, "Discord is not running");
        for i in 0..10 {
            #[cfg(windows)]
            {
                match std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{i}")) {
                    Ok(f) => return Ok((Box::new(f.try_clone()?), Box::new(f))),
                    Err(e) => last = e,
                }
            }
            #[cfg(unix)]
            {
                let mut dirs: Vec<String> = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"].iter().filter_map(|v| std::env::var(v).ok()).collect();
                dirs.push("/tmp".into());
                if let Ok(x) = std::env::var("XDG_RUNTIME_DIR") {
                    dirs.push(format!("{x}/app/com.discordapp.Discord"));
                    dirs.push(format!("{x}/snap.discord"));
                }
                for d in dirs {
                    match std::os::unix::net::UnixStream::connect(format!("{d}/discord-ipc-{i}")) {
                        Ok(s) => return Ok((Box::new(s.try_clone()?), Box::new(s))),
                        Err(e) => last = e,
                    }
                }
            }
            let _ = i;
        }
        Err(last)
    })
}

// ---------------------------------------------------------------- frames

fn write_frame(w: &mut dyn Write, op: u32, v: &Value) -> io::Result<()> {
    let body = v.to_string();
    let mut f = Vec::with_capacity(8 + body.len());
    f.extend_from_slice(&op.to_le_bytes());
    f.extend_from_slice(&(body.len() as u32).to_le_bytes());
    f.extend_from_slice(body.as_bytes());
    w.write_all(&f)?;
    w.flush()
}

fn read_frame(r: &mut dyn Read) -> io::Result<(u32, Value)> {
    let mut h = [0u8; 8];
    r.read_exact(&mut h)?;
    let op = u32::from_le_bytes([h[0], h[1], h[2], h[3]]);
    let len = u32::from_le_bytes([h[4], h[5], h[6], h[7]]);
    if len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
    }
    let mut b = vec![0u8; len as usize];
    r.read_exact(&mut b)?;
    let v = serde_json::from_slice(&b).unwrap_or(Value::Null);
    Ok((op, v))
}

struct Conn {
    r: Box<dyn Read + Send>,
    w: Box<dyn Write + Send>,
    n: u64,
    /// Dispatched events read while waiting for an answer.
    events: Vec<Value>,
}

impl Conn {
    /// Send a command (optionally for an event subscription) and wait for its answer.
    fn call(&mut self, cmd: &str, evt: Option<&str>, args: Value) -> Result<Value> {
        self.n += 1;
        let nonce = format!("rb{}", self.n);
        let mut req = json!({ "cmd": cmd, "args": args, "nonce": nonce });
        if let Some(e) = evt {
            req["evt"] = json!(e);
        }
        write_frame(&mut *self.w, 1, &req)?;
        loop {
            let (op, v) = read_frame(&mut *self.r)?;
            match op {
                2 => bail!("Discord closed the connection"),
                3 => write_frame(&mut *self.w, 4, &v)?,
                _ => {}
            }
            if v["nonce"] == json!(nonce) {
                if v["evt"] == "ERROR" {
                    bail!("{}", v["data"]["message"].as_str().unwrap_or("Discord refused the request"));
                }
                return Ok(v["data"].clone());
            }
            if v["cmd"] == "DISPATCH" {
                self.events.push(v);
            }
        }
    }

    fn request(&mut self, cmd: &str, args: Value) -> Result<Value> {
        self.call(cmd, None, args)
    }
}

// ---------------------------------------------------------------- shared state

enum Cmd {
    Control { op: String, channel_id: Option<String>, reply: Sender<Result<(), String>> },
    Clear,
}

struct Shared {
    snap: Mutex<Value>,
    last_use: Mutex<Instant>,
    cmds: Mutex<Sender<Cmd>>,
    cmd_rx: Mutex<Option<Receiver<Cmd>>>,
    running: AtomicBool,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn base_snapshot(state: &str, error: Option<&str>) -> Value {
    json!({ "state": state, "error": error, "muted": null, "deafened": null, "channel": null,
            "guilds": [], "notifications": [], "t": now_ms() })
}

/// Ids of all voice channels the snapshot knows.
fn voice_channels(snap: &Value) -> Vec<String> {
    snap["guilds"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|g| g["channels"].as_array().into_iter().flatten())
        .filter_map(|c| c["id"].as_str().map(String::from))
        .collect()
}

pub struct Discord {
    connector: Connector,
    token_url: String,
    poll: Duration,
    workers: Mutex<HashMap<String, Arc<Shared>>>,
}

impl Discord {
    pub fn new(connector: Connector, token_url: &str, poll: Duration) -> Arc<Discord> {
        Arc::new(Discord { connector, token_url: token_url.into(), poll, workers: Mutex::default() })
    }

    fn worker(self: &Arc<Self>, ctx: &ProviderCtx, param: &str, id: String, secret: String) -> Arc<Shared> {
        let mut map = self.workers.lock().unwrap();
        let sh = map
            .entry(param.to_string())
            .or_insert_with(|| {
                let (tx, rx) = mpsc::channel();
                Arc::new(Shared {
                    snap: Mutex::new(base_snapshot("starting", None)),
                    last_use: Mutex::new(Instant::now()),
                    cmds: Mutex::new(tx),
                    cmd_rx: Mutex::new(Some(rx)),
                    running: AtomicBool::new(false),
                })
            })
            .clone();
        *sh.last_use.lock().unwrap() = Instant::now();
        if !sh.running.swap(true, Ordering::SeqCst) {
            // A finished thread hands its receiver back; without one a fresh channel is made.
            let rx = sh.cmd_rx.lock().unwrap().take().unwrap_or_else(|| {
                let (tx, rx) = mpsc::channel();
                *sh.cmds.lock().unwrap() = tx;
                rx
            });
            let (me, shc, http, secrets) = (self.clone(), sh.clone(), ctx.http.clone(), ctx.secrets.clone());
            std::thread::spawn(move || {
                run_worker(&me, &shc, &rx, &http, &*secrets, &id, &secret);
                *shc.cmd_rx.lock().unwrap() = Some(rx);
                shc.running.store(false, Ordering::SeqCst);
            });
        }
        sh
    }

    fn existing(&self, param: &str) -> Option<Arc<Shared>> {
        self.workers.lock().unwrap().get(param).cloned()
    }
}

fn param_of(w: &Widget) -> Option<String> {
    let id = w.options.get("client_id")?.as_str().filter(|s| !s.is_empty())?;
    let sec = w.options.get("client_secret")?.as_str().filter(|s| !s.is_empty())?;
    Some(format!("{id}|{sec}"))
}

pub struct DiscordFeed(pub Arc<Discord>);

impl Provider for DiscordFeed {
    fn name(&self) -> &'static str {
        "discord"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(2)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let param = param.unwrap_or("");
        let (id_name, sec_name) = param.split_once('|').unwrap_or((param, ""));
        let have = |n: &str| ctx.secrets.get(n).is_some_and(|v| !v.is_empty());
        if !have(id_name) || !have(sec_name) {
            return Ok(base_snapshot(
                "no_credentials",
                Some(&format!("create a Discord application and store its client id as the secret '{id_name}' and its client secret as '{sec_name}'")),
            ));
        }
        let sh = self.0.worker(ctx, param, id_name.to_string(), sec_name.to_string());
        let v = sh.snap.lock().unwrap().clone();
        Ok(v)
    }
}

pub struct DiscordActions(pub Arc<Discord>);

impl ActionHandler for DiscordActions {
    fn actions(&self) -> &'static [&'static str] {
        &["discord.control", "discord.open", "discord.clear"]
    }
    fn handle(&self, _ctx: &ProviderCtx, w: &Widget, action: &str, args: &Value) -> Result<Value> {
        if !w.kind.starts_with("discord") {
            bail!("not a Discord widget");
        }
        let sh = param_of(w).and_then(|p| self.0.existing(&p)).ok_or_else(|| anyhow!("Discord is not connected"))?;
        if action == "discord.clear" {
            sh.cmds.lock().unwrap().send(Cmd::Clear).map_err(|_| anyhow!("Discord is not connected"))?;
            return Ok(Value::Null);
        }
        if w.options.get("control").and_then(Value::as_bool) != Some(true) {
            bail!("controlling Discord is turned off in the widget's settings");
        }
        let snap = sh.snap.lock().unwrap().clone();
        if snap["state"] != "ok" {
            bail!("Discord is not connected");
        }
        let op = if action == "discord.open" { "open" } else { args["op"].as_str().unwrap_or("") };
        let channel_id = args["channel_id"].as_str().map(String::from);
        match op {
            "mute" | "deafen" | "leave" => {}
            "join" => {
                let id = channel_id.as_deref().unwrap_or("");
                if !voice_channels(&snap).iter().any(|c| c == id) {
                    bail!("unknown voice channel");
                }
            }
            "open" => {
                let id = channel_id.as_deref().unwrap_or("");
                let known = voice_channels(&snap).iter().any(|c| c == id)
                    || snap["notifications"].as_array().into_iter().flatten().any(|n| n["channel_id"] == json!(id))
                    || snap["channel"]["id"] == json!(id);
                if !known {
                    bail!("unknown channel");
                }
            }
            _ => bail!("unknown Discord operation"),
        }
        let (tx, rx) = mpsc::channel();
        sh.cmds
            .lock()
            .unwrap()
            .send(Cmd::Control { op: op.to_string(), channel_id, reply: tx })
            .map_err(|_| anyhow!("Discord is not connected"))?;
        rx.recv_timeout(Duration::from_secs(8)).map_err(|_| anyhow!("Discord did not answer"))?.map_err(|e| anyhow!(e))?;
        Ok(Value::Null)
    }
}

// ---------------------------------------------------------------- worker

fn run_worker(hub: &Arc<Discord>, sh: &Arc<Shared>, rx: &Receiver<Cmd>, http: &HttpClient, secrets: &dyn SecretStore, id_name: &str, sec_name: &str) {
    let set = |v: Value| *sh.snap.lock().unwrap() = v;
    loop {
        if sh.last_use.lock().unwrap().elapsed() > IDLE_STOP {
            return;
        }
        let (Some(cid), Some(csec)) = (secrets.get(id_name), secrets.get(sec_name)) else {
            set(base_snapshot("no_credentials", Some("the Discord client id or secret is missing")));
            sleep_checking(sh, Duration::from_secs(3));
            continue;
        };
        match session(hub, sh, rx, http, secrets, &cid, &csec) {
            Ok(()) => return,
            Err(Fail::NoApp) => set(base_snapshot("no_app", Some("the Discord app is not running"))),
            Err(Fail::Declined) => {
                set(base_snapshot("declined", Some("approval was declined in Discord; the widget retries in a minute")));
                sleep_checking(sh, Duration::from_secs(60));
            }
            Err(Fail::Msg(m)) => set(base_snapshot("error", Some(&secrets.redact(&m)))),
        }
        sleep_checking(sh, Duration::from_secs(3));
    }
}

fn sleep_checking(sh: &Shared, d: Duration) {
    let end = Instant::now() + d;
    while Instant::now() < end && sh.last_use.lock().unwrap().elapsed() <= IDLE_STOP {
        std::thread::sleep(Duration::from_millis(100));
    }
}

enum Fail {
    NoApp,
    Declined,
    Msg(String),
}

impl From<anyhow::Error> for Fail {
    fn from(e: anyhow::Error) -> Self {
        Fail::Msg(format!("{e}"))
    }
}
impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Self {
        Fail::Msg(format!("Discord connection lost ({e})"))
    }
}

#[derive(Clone)]
struct Tokens {
    access: String,
    refresh: String,
    expires: u64,
}

fn token_key(cid: &str) -> String {
    format!("discord.tokens.{cid}")
}

fn load_tokens(secrets: &dyn SecretStore, cid: &str) -> Option<Tokens> {
    let v: Value = serde_json::from_str(&secrets.get(&token_key(cid))?).ok()?;
    Some(Tokens { access: v["access"].as_str()?.into(), refresh: v["refresh"].as_str().unwrap_or("").into(), expires: v["expires"].as_u64().unwrap_or(0) })
}

fn save_tokens(secrets: &dyn SecretStore, cid: &str, t: Option<&Tokens>) {
    let v = t.map(|t| json!({ "access": t.access, "refresh": t.refresh, "expires": t.expires }).to_string());
    let _ = secrets.set(&token_key(cid), v);
}

fn tokens_from(v: &Value) -> Result<Tokens> {
    let access = v["access_token"].as_str().ok_or_else(|| {
        anyhow!("Discord did not return a token: {}", v["error_description"].as_str().or(v["error"].as_str()).unwrap_or("unknown error"))
    })?;
    Ok(Tokens {
        access: access.into(),
        refresh: v["refresh_token"].as_str().unwrap_or("").into(),
        expires: now_ms() / 1000 + v["expires_in"].as_u64().unwrap_or(3600),
    })
}

fn exchange(http: &HttpClient, url: &str, cid: &str, csec: &str, grant: &[(&str, &str)]) -> Result<Tokens> {
    let mut f = vec![("client_id", cid), ("client_secret", csec)];
    f.extend_from_slice(grant);
    let v = http.post_form(url, &f).map_err(|_| anyhow!("the Discord token request failed (check the client secret)"))?;
    tokens_from(&v)
}

fn session(hub: &Arc<Discord>, sh: &Arc<Shared>, rx: &Receiver<Cmd>, http: &HttpClient, secrets: &dyn SecretStore, cid: &str, csec: &str) -> Result<(), Fail> {
    let set = |v: Value| *sh.snap.lock().unwrap() = v;
    let (r, w) = (hub.connector)().map_err(|_| Fail::NoApp)?;
    let mut c = Conn { r, w, n: 0, events: Vec::new() };
    write_frame(&mut *c.w, 0, &json!({ "v": 1, "client_id": cid }))?;
    loop {
        let (op, v) = read_frame(&mut *c.r)?;
        if op == 2 {
            return Err(Fail::Msg(format!("Discord refused the client id ({})", v["message"].as_str().unwrap_or("closed"))));
        }
        if v["evt"] == "READY" {
            break;
        }
    }
    // --- sign in: saved tokens (refreshed when due), else the AUTHORIZE prompt in Discord
    let mut tokens = load_tokens(secrets, cid);
    if let Some(t) = &tokens {
        if t.expires < now_ms() / 1000 + 60 && !t.refresh.is_empty() {
            tokens = exchange(http, &hub.token_url, cid, csec, &[("grant_type", "refresh_token"), ("refresh_token", &t.refresh)]).ok();
        }
    }
    let mut authed = false;
    if let Some(t) = &tokens {
        if c.request("AUTHENTICATE", json!({ "access_token": t.access })).is_ok() {
            save_tokens(secrets, cid, Some(t));
            authed = true;
        }
    }
    if !authed {
        save_tokens(secrets, cid, None);
        set(base_snapshot("needs_approval", Some("approve the connection in the Discord app")));
        let code = match c.request("AUTHORIZE", json!({ "client_id": cid, "scopes": SCOPES })) {
            Ok(d) => d["code"].as_str().map(String::from).ok_or_else(|| Fail::Msg("Discord gave no code".into()))?,
            Err(e) => {
                let m = format!("{e}").to_lowercase();
                return Err(if m.contains("reject") || m.contains("denied") || m.contains("cancel") { Fail::Declined } else { Fail::Msg(format!("{e}")) });
            }
        };
        let t = exchange(http, &hub.token_url, cid, csec, &[("grant_type", "authorization_code"), ("code", &code)])?;
        c.request("AUTHENTICATE", json!({ "access_token": t.access }))?;
        save_tokens(secrets, cid, Some(&t));
    }
    let _ = c.call("SUBSCRIBE", Some("NOTIFICATION_CREATE"), json!({})); // needs a scope; the widget works without
    c.events.clear();
    let mut notes: Vec<Value> = Vec::new();
    let (mut guilds, mut guilds_at) = (Value::Array(vec![]), None::<Instant>);
    let (mut muted, mut deaf) = (Value::Null, Value::Null);
    let mut next_poll = Instant::now();
    loop {
        if sh.last_use.lock().unwrap().elapsed() > IDLE_STOP {
            return Ok(());
        }
        // commands first, then the periodic poll
        let wait = next_poll.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
        if let Ok(cmd) = rx.recv_timeout(wait.min(Duration::from_millis(200))) {
            match cmd {
                Cmd::Clear => notes.clear(),
                Cmd::Control { op, channel_id, reply } => {
                    let res = control(&mut c, &op, channel_id.as_deref(), &muted, &deaf);
                    let _ = reply.send(res.map_err(|e| e.to_string()));
                    next_poll = Instant::now(); // show the result at once
                }
            }
        }
        if Instant::now() < next_poll {
            continue;
        }
        next_poll = Instant::now() + hub.poll;
        let vs = c.request("GET_VOICE_SETTINGS", json!({}))?;
        muted = vs["mute"].clone();
        deaf = vs["deaf"].clone();
        let sel = c.request("GET_SELECTED_VOICE_CHANNEL", json!({}))?;
        if guilds_at.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
            guilds = list_guilds(&mut c);
            guilds_at = Some(Instant::now());
        }
        for e in std::mem::take(&mut c.events) {
            if e["evt"] == "NOTIFICATION_CREATE" {
                notes.insert(0, note_from(&e["data"]));
                notes.truncate(MAX_NOTES);
            }
        }
        set(json!({
            "state": "ok", "error": null, "muted": muted, "deafened": deaf,
            "channel": channel_json(&sel), "guilds": guilds, "notifications": notes, "t": now_ms(),
        }));
    }
}

fn trunc(v: &Value, n: usize) -> String {
    v.as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(n).collect()
}

fn note_from(d: &Value) -> Value {
    let body = if d["body"].as_str().is_some_and(|b| !b.is_empty()) { &d["body"] } else { &d["message"]["content"] };
    json!({
        "t": now_ms(), "id": trunc(&d["message"]["id"], 32), "channel_id": trunc(&d["channel_id"], 32),
        "title": trunc(&d["title"], 80), "body": trunc(body, 200),
        "author": trunc(&d["message"]["author"]["username"], 40),
    })
}

fn channel_json(sel: &Value) -> Value {
    if !sel.is_object() || sel["id"].is_null() {
        return Value::Null;
    }
    let users: Vec<Value> = sel["voice_states"]
        .as_array()
        .into_iter()
        .flatten()
        .take(50)
        .map(|s| {
            let vs = &s["voice_state"];
            let name = if s["nick"].as_str().is_some_and(|n| !n.is_empty()) { &s["nick"] } else { &s["user"]["username"] };
            json!({
                "id": trunc(&s["user"]["id"], 32),
                "name": trunc(name, 40),
                "muted": vs["mute"].as_bool().unwrap_or(false) || vs["self_mute"].as_bool().unwrap_or(false),
                "deaf": vs["deaf"].as_bool().unwrap_or(false) || vs["self_deaf"].as_bool().unwrap_or(false),
            })
        })
        .collect();
    json!({ "id": trunc(&sel["id"], 32), "name": trunc(&sel["name"], 60), "guild_id": trunc(&sel["guild_id"], 32), "users": users })
}

/// Servers with their voice channels (at most 15 servers, 30 channels each).
fn list_guilds(c: &mut Conn) -> Value {
    let Ok(g) = c.request("GET_GUILDS", json!({})) else { return Value::Array(vec![]) };
    let mut out = Vec::new();
    for guild in g["guilds"].as_array().into_iter().flatten().take(15) {
        let gid = trunc(&guild["id"], 32);
        let chans = c.request("GET_CHANNELS", json!({ "guild_id": gid })).ok();
        let voice: Vec<Value> = chans
            .as_ref()
            .and_then(|d| d["channels"].as_array())
            .into_iter()
            .flatten()
            .filter(|ch| ch["type"] == 2)
            .take(30)
            .map(|ch| json!({ "id": trunc(&ch["id"], 32), "name": trunc(&ch["name"], 60) }))
            .collect();
        out.push(json!({ "id": gid, "name": trunc(&guild["name"], 60), "channels": voice }));
    }
    Value::Array(out)
}

fn control(c: &mut Conn, op: &str, channel: Option<&str>, muted: &Value, deaf: &Value) -> Result<()> {
    match op {
        "mute" => c.request("SET_VOICE_SETTINGS", json!({ "mute": !muted.as_bool().unwrap_or(false) })).map(|_| ()),
        "deafen" => c.request("SET_VOICE_SETTINGS", json!({ "deaf": !deaf.as_bool().unwrap_or(false) })).map(|_| ()),
        "leave" => c.request("SELECT_VOICE_CHANNEL", json!({ "channel_id": null })).map(|_| ()),
        "join" => c.request("SELECT_VOICE_CHANNEL", json!({ "channel_id": channel, "force": true })).map(|_| ()),
        "open" => c.request("SELECT_TEXT_CHANNEL", json!({ "channel_id": channel })).map(|_| ()),
        _ => bail!("unknown Discord operation"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{MemSecretStore, WidgetDataStore};
    use crate::server::ManualClock;
    use std::net::{TcpListener, TcpStream};

    type Log = Arc<Mutex<Vec<String>>>;

    /// A fake Discord: handshake, READY, AUTHORIZE/AUTHENTICATE, the voice requests, one notification.
    fn stub_discord(log: Log, accept_token: &'static str) -> Connector {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                let log = log.clone();
                std::thread::spawn(move || {
                    let mut muted = false;
                    let mut sent_note = false;
                    let mut in_channel = true;
                    let Ok((0, hs)) = read_frame(&mut s) else { return };
                    log.lock().unwrap().push(format!("hello {}", hs["client_id"]));
                    let _ = write_frame(&mut s, 1, &json!({ "cmd": "DISPATCH", "evt": "READY", "data": {} }));
                    while let Ok((_, m)) = read_frame(&mut s) {
                        let cmd = m["cmd"].as_str().unwrap_or("").to_string();
                        log.lock().unwrap().push(format!("{cmd} {}", m["args"]));
                        let reply = |s: &mut TcpStream, data: Value| {
                            let _ = write_frame(s, 1, &json!({ "cmd": cmd, "data": data, "evt": null, "nonce": m["nonce"] }));
                        };
                        match cmd.as_str() {
                            "AUTHORIZE" => reply(&mut s, json!({ "code": "CODE1" })),
                            "AUTHENTICATE" => {
                                if m["args"]["access_token"] == accept_token {
                                    reply(&mut s, json!({ "user": { "username": "me" } }));
                                } else {
                                    let _ = write_frame(&mut s, 1, &json!({ "cmd": cmd, "evt": "ERROR", "data": { "code": 4009, "message": "Invalid token" }, "nonce": m["nonce"] }));
                                }
                            }
                            "SUBSCRIBE" => reply(&mut s, json!({ "evt": "NOTIFICATION_CREATE" })),
                            "GET_VOICE_SETTINGS" => reply(&mut s, json!({ "mute": muted, "deaf": false })),
                            "SET_VOICE_SETTINGS" => {
                                muted = m["args"]["mute"].as_bool().unwrap_or(muted);
                                reply(&mut s, json!({ "mute": muted }))
                            }
                            "GET_SELECTED_VOICE_CHANNEL" => {
                                if !sent_note {
                                    sent_note = true;
                                    let _ = write_frame(
                                        &mut s,
                                        1,
                                        &json!({ "cmd": "DISPATCH", "evt": "NOTIFICATION_CREATE", "data": {
                                        "channel_id": "300", "title": "Ann", "body": "hello there\nnext line",
                                        "message": { "id": "m1", "author": { "username": "ann" } } } }),
                                    );
                                }
                                if in_channel {
                                    reply(&mut s, json!({ "id": "200", "name": "General", "guild_id": "100", "voice_states": [
                                        { "nick": "Annie", "user": { "id": "1", "username": "ann" }, "voice_state": { "mute": false, "self_mute": true, "deaf": false, "self_deaf": false } },
                                        { "user": { "id": "2", "username": "bob" }, "voice_state": {} } ] }))
                                } else {
                                    reply(&mut s, Value::Null)
                                }
                            }
                            "SELECT_VOICE_CHANNEL" => {
                                in_channel = !m["args"]["channel_id"].is_null();
                                reply(&mut s, Value::Null)
                            }
                            "GET_GUILDS" => reply(&mut s, json!({ "guilds": [ { "id": "100", "name": "Home" } ] })),
                            "GET_CHANNELS" => reply(
                                &mut s,
                                json!({ "channels": [
                                { "id": "200", "name": "General", "type": 2 }, { "id": "201", "name": "text", "type": 0 }, { "id": "202", "name": "AFK", "type": 2 } ] }),
                            ),
                            _ => reply(&mut s, Value::Null),
                        }
                    }
                });
            }
        });
        Arc::new(move || {
            let s = TcpStream::connect(addr)?;
            Ok((Box::new(s.try_clone()?) as Box<dyn Read + Send>, Box::new(s) as Box<dyn Write + Send>))
        })
    }

    fn token_server() -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                let mut req = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    req.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&req).to_string();
                    let want = text.split("\r\n").find_map(|l| l.to_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                    if n == 0 || text.split_once("\r\n\r\n").is_some_and(|(_, b)| b.len() >= want) {
                        break;
                    }
                }
                let req = String::from_utf8_lossy(&req).to_string();
                assert!(req.contains("grant_type=authorization_code") && req.contains("code=CODE1") && req.contains("client_secret=SEC"), "{req}");
                let body = json!({ "access_token": "TOK1", "refresh_token": "REF1", "expires_in": 3600, "scope": "rpc" }).to_string();
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(body.as_bytes());
            }
        });
        format!("http://{addr}/token")
    }

    fn ctx(secrets: Arc<MemSecretStore>) -> ProviderCtx {
        let dir = std::env::temp_dir();
        ProviderCtx {
            secrets,
            data_dir: dir.clone(),
            widget_data: Arc::new(WidgetDataStore::open(dir.join("rb-discord-test")).unwrap()),
            http: HttpClient::default(),
            clock: Arc::new(ManualClock::new(1)),
        }
    }

    const PARAM: &str = "discord_client_id|discord_client_secret";

    fn wait_state(feed: &DiscordFeed, c: &ProviderCtx, want: &str) -> Value {
        for _ in 0..100 {
            let v = feed.sample(c, Some(PARAM)).unwrap();
            if v["state"] == want {
                return v;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("never reached state {want}: {:?}", feed.sample(c, Some(PARAM)));
    }

    fn widget(kind: &str, control: bool) -> Widget {
        let mut w = Widget { kind: kind.into(), ..Widget::default() };
        w.options.insert("client_id".into(), json!("discord_client_id"));
        w.options.insert("client_secret".into(), json!("discord_client_secret"));
        w.options.insert("control".into(), json!(control));
        w
    }

    fn creds() -> Arc<MemSecretStore> {
        let secrets = Arc::new(MemSecretStore::new());
        secrets.set("discord_client_id", Some("555".into())).unwrap();
        secrets.set("discord_client_secret", Some("SEC".into())).unwrap();
        secrets
    }

    #[test]
    fn missing_credentials_are_reported_without_a_worker() {
        let hub = Discord::new(Arc::new(|| Err(io::Error::other("no"))), TOKEN_URL, Duration::from_millis(50));
        let c = ctx(Arc::new(MemSecretStore::new()));
        let v = DiscordFeed(hub.clone()).sample(&c, Some(PARAM)).unwrap();
        assert_eq!(v["state"], "no_credentials");
        assert!(hub.workers.lock().unwrap().is_empty());
    }

    #[test]
    fn no_discord_running_is_a_state() {
        let hub = Discord::new(Arc::new(|| Err(io::Error::new(io::ErrorKind::NotFound, "none"))), TOKEN_URL, Duration::from_millis(50));
        let c = ctx(creds());
        wait_state(&DiscordFeed(hub), &c, "no_app");
    }

    #[test]
    fn authorizes_once_then_reads_voice_state_notifications_and_controls() {
        let log: Log = Arc::default();
        let hub = Discord::new(stub_discord(log.clone(), "TOK1"), &token_server(), Duration::from_millis(50));
        let secrets = creds();
        let c = ctx(secrets.clone());
        let feed = DiscordFeed(hub.clone());
        let v = wait_state(&feed, &c, "ok");
        assert_eq!(v["channel"]["name"], "General");
        assert_eq!(v["channel"]["users"][0]["name"], "Annie");
        assert_eq!(v["channel"]["users"][0]["muted"], true);
        assert_eq!(v["guilds"][0]["channels"].as_array().unwrap().len(), 2, "voice channels only");
        // tokens were kept in the secret store, never in the feed
        assert!(secrets.get("discord.tokens.555").unwrap().contains("TOK1"));
        assert!(!v.to_string().contains("TOK1"));
        // the notification dispatch arrives during polling
        let v = loop {
            let v = feed.sample(&c, Some(PARAM)).unwrap();
            if !v["notifications"].as_array().unwrap().is_empty() {
                break v;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(v["notifications"][0]["body"], "hello therenext line");

        let actions = DiscordActions(hub.clone());
        // control off -> refused, nothing sent
        assert!(actions.handle(&c, &widget("discord", false), "discord.control", &json!({ "op": "mute" })).is_err());
        let w = widget("discord", true);
        actions.handle(&c, &w, "discord.control", &json!({ "op": "mute" })).unwrap();
        assert!(actions.handle(&c, &w, "discord.control", &json!({ "op": "join", "channel_id": "999" })).is_err());
        assert!(actions.handle(&c, &w, "discord.control", &json!({ "op": "kick" })).is_err());
        actions.handle(&c, &w, "discord.control", &json!({ "op": "join", "channel_id": "202" })).unwrap();
        actions.handle(&c, &w, "discord.open", &json!({ "channel_id": "300" })).unwrap();
        assert!(actions.handle(&c, &w, "discord.open", &json!({ "channel_id": "1" })).is_err());
        actions.handle(&c, &w, "discord.control", &json!({ "op": "leave" })).unwrap();
        let l = log.lock().unwrap().clone();
        assert!(l.iter().any(|x| x.starts_with("SET_VOICE_SETTINGS") && x.contains("\"mute\":true")));
        assert!(l.iter().any(|x| x.starts_with("SELECT_VOICE_CHANNEL") && x.contains("202")));
        assert!(l.iter().any(|x| x.starts_with("SELECT_TEXT_CHANNEL") && x.contains("300")));
        assert!(!l.iter().any(|x| x.contains("999")));
        assert_eq!(l.iter().filter(|x| x.starts_with("AUTHORIZE")).count(), 1);
        actions.handle(&c, &widget("discord-pings", false), "discord.clear", &Value::Null).unwrap();
    }

    #[test]
    fn saved_tokens_skip_the_prompt_and_a_bad_token_falls_back_to_it() {
        let log: Log = Arc::default();
        let hub = Discord::new(stub_discord(log.clone(), "TOK1"), &token_server(), Duration::from_millis(50));
        let secrets = creds();
        secrets
            .set("discord.tokens.555", Some(json!({ "access": "TOK1", "refresh": "R", "expires": now_ms() / 1000 + 9999 }).to_string()))
            .unwrap();
        let c = ctx(secrets.clone());
        wait_state(&DiscordFeed(hub), &c, "ok");
        assert!(!log.lock().unwrap().iter().any(|x| x.starts_with("AUTHORIZE")));
        // an old token the app rejects: the prompt runs again
        let log2: Log = Arc::default();
        let hub2 = Discord::new(stub_discord(log2.clone(), "TOK1"), &token_server(), Duration::from_millis(50));
        secrets
            .set("discord.tokens.555", Some(json!({ "access": "OLD", "refresh": "", "expires": now_ms() / 1000 + 9999 }).to_string()))
            .unwrap();
        wait_state(&DiscordFeed(hub2), &c, "ok");
        assert!(log2.lock().unwrap().iter().any(|x| x.starts_with("AUTHORIZE")));
    }

    #[test]
    fn frames_round_trip_and_oversize_is_refused() {
        let mut buf = Vec::new();
        write_frame(&mut buf, 1, &json!({ "a": 1 })).unwrap();
        let (op, v) = read_frame(&mut &buf[..]).unwrap();
        assert_eq!((op, v["a"].as_i64()), (1, Some(1)));
        let mut big = Vec::new();
        big.extend_from_slice(&1u32.to_le_bytes());
        big.extend_from_slice(&(MAX_FRAME + 1).to_le_bytes());
        assert!(read_frame(&mut &big[..]).is_err());
    }
}
