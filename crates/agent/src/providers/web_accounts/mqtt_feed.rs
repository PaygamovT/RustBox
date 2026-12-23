//! `mqtt`: a background connection per broker/subscription set that keeps the latest value of each
//! configured key, and `mqtt.publish` for the buttons of the widget.
//!
//! * `broker`: `host[:port]` (TLS on 8883 / `mqtts://`), `mqtt://host[:port]` for plain MQTT (loopback
//!   only), user in front: `user@host`. The password is the secret named by the widget.
//! * `topics`: one `key=topic/filter` per line.
//! * `actions`: one `id|label|topic|payload|retain(0/1)` per line, run only when `control` is on.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use super::mqtt::{topic_matches, valid_publish_topic, Conn, Opts, Packet};
use super::net::{is_loopback_host, parts, secret};
use super::tls::Tls;
use super::{opt_bool, opt_str, text_lines};
use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};

const MAX_KEYS: usize = 16;
const IDLE_STOP: Duration = Duration::from_secs(45);
const MAX_VALUE: usize = 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Broker {
    pub host: String,
    pub port: u16,
    pub tls: Tls,
    pub user: Option<String>,
}

pub fn parse_broker(s: &str) -> Result<Broker> {
    let s = s.trim();
    let (plain, rest) = match s.strip_prefix("mqtt://") {
        Some(r) => (true, r),
        None => (false, s.strip_prefix("mqtts://").unwrap_or(s)),
    };
    let (user, hostport) = match rest.rsplit_once('@') {
        Some((u, h)) if !u.is_empty() => (Some(u.to_string()), h),
        _ => (None, rest),
    };
    let default = if plain { 1883 } else { 8883 };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().map_err(|_| anyhow!("bad broker port"))?),
        None => (hostport, default),
    };
    if host.is_empty() {
        bail!("no broker address");
    }
    if plain && !is_loopback_host(host) {
        bail!("plain MQTT is only allowed for localhost; use TLS (port 8883)");
    }
    Ok(Broker { host: host.into(), port, tls: if plain { Tls::None } else { Tls::Verify }, user })
}

/// `key=topic` lines.
pub fn parse_topics(text: &str) -> Vec<(String, String)> {
    text_lines(text)
        .into_iter()
        .filter_map(|l| {
            let (k, t) = l.split_once('=')?;
            let (k, t) = (k.trim(), t.trim());
            (!k.is_empty() && !t.is_empty() && !t.contains('\0') && t.len() <= 512).then(|| (k.to_string(), t.to_string()))
        })
        .take(MAX_KEYS)
        .collect()
}

#[derive(Debug, PartialEq)]
pub struct MqttAction {
    pub id: String,
    pub topic: String,
    pub payload: String,
    pub retain: bool,
}

pub fn parse_actions(text: &str) -> Vec<MqttAction> {
    text_lines(text)
        .into_iter()
        .filter_map(|l| {
            let f: Vec<&str> = l.splitn(5, '|').map(str::trim).collect();
            if f.len() < 4 || f[0].is_empty() {
                return None;
            }
            Some(MqttAction { id: f[0].into(), topic: f[2].into(), payload: f[3].into(), retain: f.get(4).is_some_and(|r| *r == "1") })
        })
        .collect()
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

#[derive(Default)]
struct Shared {
    values: Mutex<BTreeMap<String, (String, String, i64)>>,
    connected: AtomicBool,
    last_msg: AtomicI64,
    error: Mutex<Option<String>>,
    last_poll: Mutex<Option<Instant>>,
}

#[derive(Default)]
struct Feed {
    conns: Arc<Mutex<HashMap<String, Arc<Shared>>>>,
}

fn run(conns: Arc<Mutex<HashMap<String, Arc<Shared>>>>, key: String, shared: Arc<Shared>, broker: Broker, pass: Option<String>, topics: Vec<(String, String)>) {
    let filters: Vec<String> = topics.iter().map(|(_, t)| t.clone()).collect();
    let idle = |s: &Shared| s.last_poll.lock().unwrap().is_none_or(|t| t.elapsed() > IDLE_STOP);
    'outer: while !idle(&shared) {
        let id = format!("rustbox-{:x}", now_ms() & 0xffffff);
        let conn = Conn::connect(
            &Opts { host: &broker.host, port: broker.port, tls: broker.tls, user: broker.user.as_deref(), pass: pass.as_deref(), client_id: &id, keepalive: 30 },
            Duration::from_secs(6),
        );
        match conn {
            Ok(mut c) => {
                shared.connected.store(true, Ordering::SeqCst);
                *shared.error.lock().unwrap() = None;
                if let Err(e) = c.subscribe(&filters) {
                    *shared.error.lock().unwrap() = Some(e.to_string());
                }
                let mut last_ping = Instant::now();
                loop {
                    if idle(&shared) {
                        c.disconnect();
                        break 'outer;
                    }
                    match c.next(Duration::from_millis(500)) {
                        Ok(Some(Packet::Publish { topic, payload })) => {
                            let text: String = String::from_utf8_lossy(&payload).chars().take(MAX_VALUE).collect();
                            let t = now_ms();
                            let mut vals = shared.values.lock().unwrap();
                            for (k, f) in &topics {
                                if topic_matches(f, &topic) {
                                    vals.insert(k.clone(), (topic.clone(), text.clone(), t));
                                }
                            }
                            shared.last_msg.store(t, Ordering::SeqCst);
                        }
                        Ok(_) => {}
                        Err(e) => {
                            *shared.error.lock().unwrap() = Some(e.to_string());
                            break;
                        }
                    }
                    if last_ping.elapsed() > Duration::from_secs(15) {
                        if c.ping().is_err() {
                            break;
                        }
                        last_ping = Instant::now();
                    }
                }
            }
            Err(e) => *shared.error.lock().unwrap() = Some(e.to_string()),
        }
        shared.connected.store(false, Ordering::SeqCst);
        for _ in 0..6 {
            if idle(&shared) {
                break 'outer;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    shared.connected.store(false, Ordering::SeqCst);
    conns.lock().unwrap().remove(&key);
}

impl Provider for Feed {
    fn name(&self) -> &'static str {
        "mqtt"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let p = parts(param, 3)?;
        let broker = parse_broker(p[0])?;
        super::net::check_host(&broker.host, broker.port)?;
        let topics = parse_topics(p[2]);
        if topics.is_empty() {
            bail!("no topics are set (one key=topic per line)");
        }
        let key = param.unwrap_or("").to_string();
        let shared = {
            let mut map = self.conns.lock().unwrap();
            match map.get(&key) {
                Some(s) => s.clone(),
                None => {
                    let s = Arc::new(Shared::default());
                    *s.last_poll.lock().unwrap() = Some(Instant::now());
                    map.insert(key.clone(), s.clone());
                    let (conns, sh) = (self.conns.clone(), s.clone());
                    let pass = secret(&ctx.secrets, p[1]);
                    std::thread::spawn(move || run(conns, key, sh, broker, pass, topics));
                    s
                }
            }
        };
        *shared.last_poll.lock().unwrap() = Some(Instant::now());
        let values: serde_json::Map<String, Value> = shared
            .values
            .lock()
            .unwrap()
            .iter()
            .map(|(k, (topic, v, t))| (k.clone(), json!({ "topic": topic, "value": v, "t": t })))
            .collect();
        let last = shared.last_msg.load(Ordering::SeqCst);
        Ok(json!({
            "connected": shared.connected.load(Ordering::SeqCst),
            "error": shared.error.lock().unwrap().clone().map(|e| ctx.secrets.redact(&e)),
            "last_msg": if last > 0 { json!(last) } else { Value::Null },
            "values": values,
        }))
    }
}

struct Publish;

impl ActionHandler for Publish {
    fn actions(&self) -> &'static [&'static str] {
        &["mqtt.publish"]
    }
    fn handle(&self, ctx: &ProviderCtx, w: &Widget, _a: &str, args: &Value) -> Result<Value> {
        if !opt_bool(w, "control", false) {
            bail!("MQTT actions are turned off for this widget");
        }
        let id = args["id"].as_str().ok_or_else(|| anyhow!("id is missing"))?;
        let actions = parse_actions(opt_str(w, "actions"));
        let a = actions.iter().find(|a| a.id == id).ok_or_else(|| anyhow!("unknown action '{id}'"))?;
        if !valid_publish_topic(&a.topic) {
            bail!("the topic of this action cannot be published to");
        }
        let broker = parse_broker(opt_str(w, "broker"))?;
        super::net::check_host(&broker.host, broker.port)?;
        let pass = secret(&ctx.secrets, opt_str(w, "password_secret"));
        let mut c = Conn::connect(
            &Opts { host: &broker.host, port: broker.port, tls: broker.tls, user: broker.user.as_deref(), pass: pass.as_deref(), client_id: &format!("rustbox-p{:x}", now_ms() & 0xffffff), keepalive: 30 },
            Duration::from_secs(5),
        )?;
        c.publish(&a.topic, a.payload.as_bytes(), a.retain)?;
        c.disconnect();
        Ok(Value::Null)
    }
}

pub fn register(reg: &mut Registry) {
    reg.register_provider(Box::new(Feed::default()));
    reg.register_action_handler(Box::new(Publish));
}

#[cfg(test)]
mod tests {
    use super::super::mqtt::publish_packet;
    use super::super::testutil::*;
    use super::*;
    use crate::platform::{MemSecretStore, SecretStore};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Fake broker: accepts any CONNECT, pushes two retained messages after SUBSCRIBE and records
    /// the PUBLISH packets it receives.
    #[allow(clippy::type_complexity)]
    fn broker() -> (u16, Arc<Mutex<Vec<(String, String)>>>, Arc<Mutex<Vec<String>>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let got = Arc::new(Mutex::new(Vec::new()));
        let connects = Arc::new(Mutex::new(Vec::new()));
        let (g2, c2) = (got.clone(), connects.clone());
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                let (got, connects) = (g2.clone(), c2.clone());
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    let n = s.read(&mut buf).unwrap_or(0);
                    connects.lock().unwrap().push(String::from_utf8_lossy(&buf[..n]).to_string());
                    let _ = s.write_all(&[0x20, 2, 0, 0]);
                    loop {
                        let n = s.read(&mut buf).unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        match buf[0] >> 4 {
                            8 => {
                                let _ = s.write_all(&[0x90, 3, 0, 1, 0]);
                                let _ = s.write_all(&publish_packet("home/temp", b"21.5", true));
                                let _ = s.write_all(&publish_packet("home/door/state", b"open", true));
                            }
                            3 => {
                                let tl = u16::from_be_bytes([buf[2], buf[3]]) as usize;
                                got.lock().unwrap().push((String::from_utf8_lossy(&buf[4..4 + tl]).into(), String::from_utf8_lossy(&buf[4 + tl..n.min(2 + buf[1] as usize)]).into()));
                            }
                            14 => return,
                            _ => {}
                        }
                    }
                });
            }
        });
        (port, got, connects)
    }

    #[test]
    fn values_arrive_and_the_connection_is_shared() {
        let (port, _, connects) = broker();
        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemSecretStore::new());
        secrets.set("mqpw", Some("pw123".into())).unwrap();
        let c = ctx(dir.path(), secrets);
        let mut reg = Registry::new();
        register(&mut reg);
        let p = reg.provider("mqtt").unwrap();
        let param = format!("mqtt://me@127.0.0.1:{port}|mqpw|temp=home/temp\ndoor=home/+/state");
        let first = p.sample(&c, Some(&param)).unwrap();
        assert!(first["values"].as_object().unwrap().is_empty() || first["connected"] == true);
        let mut v = Value::Null;
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(100));
            v = p.sample(&c, Some(&param)).unwrap();
            if v["values"].as_object().unwrap().len() == 2 {
                break;
            }
        }
        assert_eq!(v["connected"], true);
        assert_eq!(v["values"]["temp"]["value"], "21.5");
        assert_eq!(v["values"]["door"]["topic"], "home/door/state");
        assert!(v["last_msg"].is_i64());
        assert_eq!(connects.lock().unwrap().len(), 1, "samples share one connection");
        assert!(connects.lock().unwrap()[0].contains("pw123") && !v.to_string().contains("pw123"));
        assert!(p.sample(&c, Some("mqtt://192.168.0.9|x|a=b")).is_err());
        assert!(p.sample(&c, Some(&format!("mqtt://127.0.0.1:{port}|x|\n"))).is_err());
    }

    #[test]
    fn publish_needs_control_and_a_configured_action() {
        let (port, got, _) = broker();
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path(), Arc::new(MemSecretStore::new()));
        let mut reg = Registry::new();
        register(&mut reg);
        let h = reg.action_handler("mqtt.publish").unwrap();
        let w = |control: bool| {
            widget("mqtt", json!({"broker": format!("mqtt://127.0.0.1:{port}"), "control": control,
                "actions": "light|Light|home/light/set|ON|1\nbad|Bad|home/#|x\n$sys|Sys|$SYS/x|y"}))
        };
        assert!(h.handle(&c, &w(false), "mqtt.publish", &json!({"id": "light"})).is_err());
        assert!(h.handle(&c, &w(true), "mqtt.publish", &json!({"id": "nope"})).is_err());
        assert!(h.handle(&c, &w(true), "mqtt.publish", &json!({"id": "bad"})).is_err());
        assert!(h.handle(&c, &w(true), "mqtt.publish", &json!({"id": "$sys"})).is_err());
        h.handle(&c, &w(true), "mqtt.publish", &json!({"id": "light"})).unwrap();
        for _ in 0..30 {
            if !got.lock().unwrap().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(*got.lock().unwrap(), [("home/light/set".to_string(), "ON".to_string())]);
    }

    #[test]
    fn config_parsers() {
        let b = parse_broker("bob@broker.lan:8884").unwrap();
        assert_eq!((b.user.as_deref(), b.port, b.tls), (Some("bob"), 8884, Tls::Verify));
        assert_eq!(parse_broker("mqtt://localhost").unwrap().port, 1883);
        assert!(parse_broker("mqtt://10.0.0.1").is_err());
        assert!(parse_broker("").is_err());
        assert_eq!(parse_topics("a=x/y\nbroken\n=z\nb = q/#").len(), 2);
        assert_eq!(parse_actions("id|L|t/x|go|1\nshort|a").len(), 1);
    }
}
