//! Home Assistant: `ha` (entity states + switching), `ha-voice` (conversation) and `hadash`
//! (reachability of the dashboard address). The long-lived token is a secret.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use super::net::{parts, require_secret, url_encode, Net, Target};
use super::{opt_bool, opt_str, text_lines};
use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};

const MAX_ENTITIES: usize = 24;

/// `light.kitchen|Kitchen` lines -> `(entity_id, label)`.
pub fn parse_items(text: &str) -> Vec<(String, String)> {
    text_lines(text)
        .into_iter()
        .filter_map(|l| {
            let (id, label) = l.split_once('|').unwrap_or((l, ""));
            let id = id.trim();
            valid_entity(id).then(|| (id.to_string(), label.trim().to_string()))
        })
        .take(MAX_ENTITIES)
        .collect()
}

pub fn valid_entity(id: &str) -> bool {
    let Some((d, n)) = id.split_once('.') else { return false };
    !d.is_empty()
        && !n.is_empty()
        && id.len() <= 100
        && d.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn bearer(token: &str) -> String {
    format!("Bearer {token}")
}

fn base(url: &str) -> Result<String> {
    let t = Target::parse(url)?;
    super::net::check_host(&t.host, t.port)?;
    Ok(t.clean_url().trim_end_matches('/').to_string())
}

struct HaFeed {
    net: Net,
}

impl Provider for HaFeed {
    fn name(&self) -> &'static str {
        "ha"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(5)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let p = parts(param, 3)?;
        let base = base(p[0])?;
        let token = require_secret(&ctx.secrets, p[1])?;
        let auth = bearer(&token);
        let items = parse_items(p[2]);
        if items.is_empty() {
            bail!("no entities are set");
        }
        let mut out = Vec::new();
        let mut first_err = None;
        for (id, label) in items {
            match self.net.get_json(&format!("{base}/api/states/{}", url_encode(&id)), &[("Authorization", &auth)]) {
                Ok(v) => out.push(shape_entity(&id, &label, &v)),
                Err(e) if e.to_string().contains("HTTP 404") => {
                    out.push(json!({ "id": id, "label": label, "domain": domain(&id), "state": "missing" }))
                }
                Err(e) => {
                    first_err.get_or_insert(e);
                }
            }
        }
        if out.is_empty() {
            return Err(first_err.unwrap_or_else(|| anyhow!("no answer")));
        }
        Ok(json!({ "entities": out }))
    }
}

fn domain(id: &str) -> &str {
    id.split('.').next().unwrap_or("")
}

fn shape_entity(id: &str, label: &str, v: &Value) -> Value {
    let a = &v["attributes"];
    let name = a["friendly_name"].as_str().unwrap_or(id);
    let mut e = json!({
        "id": id,
        "label": if label.is_empty() { name } else { label },
        "name": name,
        "domain": domain(id),
        "state": v["state"].as_str().unwrap_or("unknown"),
    });
    if let Some(u) = a["unit_of_measurement"].as_str() {
        e["unit"] = json!(u);
    }
    if let Some(c) = a["device_class"].as_str() {
        e["device_class"] = json!(c);
    }
    if let Some(b) = a["brightness"].as_f64() {
        e["brightness"] = json!((b / 255.0 * 100.0).round());
    }
    e
}

/// `(service domain, service)` for an entity domain and operation; `state` decides toggles of
/// locks and covers. `None` = not allowed.
pub fn service_for(entity: &str, op: &str, state: &str) -> Option<(&'static str, &'static str)> {
    let d = domain(entity);
    Some(match (d, op) {
        ("light", "toggle") => ("light", "toggle"),
        ("switch", "toggle") => ("switch", "toggle"),
        ("input_boolean", "toggle") => ("input_boolean", "toggle"),
        ("fan", "toggle") => ("fan", "toggle"),
        ("automation", "toggle") => ("automation", "toggle"),
        ("light" | "switch" | "input_boolean" | "fan" | "automation", "turn_on") => (d_static(d)?, "turn_on"),
        ("light" | "switch" | "input_boolean" | "fan" | "automation", "turn_off") => (d_static(d)?, "turn_off"),
        ("scene", "run" | "turn_on" | "toggle") => ("scene", "turn_on"),
        ("script", "run" | "turn_on" | "toggle") => ("script", "turn_on"),
        ("button", "press" | "toggle") => ("button", "press"),
        ("input_button", "press" | "toggle") => ("input_button", "press"),
        ("lock", "toggle") => ("lock", if state == "locked" { "unlock" } else { "lock" }),
        ("lock", "lock") => ("lock", "lock"),
        ("lock", "unlock") => ("lock", "unlock"),
        ("cover", "toggle") => ("cover", if state == "closed" || state == "closing" { "open_cover" } else { "close_cover" }),
        ("cover", "open") => ("cover", "open_cover"),
        ("cover", "close") => ("cover", "close_cover"),
        _ => return None,
    })
}

fn d_static(d: &str) -> Option<&'static str> {
    ["light", "switch", "input_boolean", "fan", "automation"].into_iter().find(|x| *x == d)
}

struct HaActions {
    net: Net,
}

impl ActionHandler for HaActions {
    fn actions(&self) -> &'static [&'static str] {
        &["ha.call"]
    }
    fn handle(&self, ctx: &ProviderCtx, w: &Widget, _a: &str, args: &Value) -> Result<Value> {
        if !opt_bool(w, "control", true) {
            bail!("switching is turned off for this widget");
        }
        let id = args["entity_id"].as_str().ok_or_else(|| anyhow!("entity_id is missing"))?;
        let op = args["op"].as_str().unwrap_or("toggle");
        let items = parse_items(opt_str(w, "items"));
        if !items.iter().any(|(i, _)| i == id) {
            bail!("'{id}' is not one of this widget's entities");
        }
        let base = base(opt_str(w, "url"))?;
        let token = require_secret(&ctx.secrets, opt_str(w, "token"))?;
        let auth = bearer(&token);
        let st = self.net.get_json(&format!("{base}/api/states/{}", url_encode(id)), &[("Authorization", &auth)])?;
        let state = st["state"].as_str().unwrap_or("");
        let (d, s) = service_for(id, op, state).ok_or_else(|| anyhow!("'{op}' is not allowed for {id}"))?;
        self.net.post_json(&format!("{base}/api/services/{d}/{s}"), &json!({ "entity_id": id }), &[("Authorization", &auth)])?;
        Ok(Value::Null)
    }
}

/// Last reply per Home Assistant address, shown by `ha-voice`.
type VoiceLog = Arc<Mutex<HashMap<String, Value>>>;

struct VoiceFeed {
    net: Net,
    log: VoiceLog,
}

impl Provider for VoiceFeed {
    fn name(&self) -> &'static str {
        "ha-voice"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(10)
    }
    fn sample(&self, _: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let url = param.ok_or_else(|| anyhow!("the widget is not set up"))?;
        let base = base(url)?;
        // 401 without a token still proves the server is there.
        let reachable = self.net.status(&format!("{base}/api/"), &[]).is_ok();
        let last = self.log.lock().unwrap().get(&base).cloned().unwrap_or(Value::Null);
        Ok(json!({ "reachable": reachable, "last": last }))
    }
}

struct VoiceAction {
    net: Net,
    log: VoiceLog,
}

impl ActionHandler for VoiceAction {
    fn actions(&self) -> &'static [&'static str] {
        &["ha.voice"]
    }
    fn handle(&self, ctx: &ProviderCtx, w: &Widget, _a: &str, args: &Value) -> Result<Value> {
        if !opt_bool(w, "control", false) {
            bail!("voice requests are turned off for this widget");
        }
        let text = args["text"].as_str().unwrap_or("").trim();
        if text.is_empty() || text.chars().count() > 300 || text.chars().any(char::is_control) {
            bail!("the request must be 1-300 characters of text");
        }
        let base = base(opt_str(w, "url"))?;
        let token = require_secret(&ctx.secrets, opt_str(w, "token"))?;
        let mut body = json!({ "text": text });
        let lang = opt_str(w, "language").trim();
        if !lang.is_empty() && lang.len() <= 12 && lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            body["language"] = json!(lang);
        }
        let r = self.net.post_json(&format!("{base}/api/conversation/process"), &body, &[("Authorization", &bearer(&token))])?;
        let reply = r["response"]["speech"]["plain"]["speech"].as_str().unwrap_or("").chars().take(600).collect::<String>();
        let entry = json!({ "text": text, "reply": reply, "t": ctx.clock.now_ms() });
        self.log.lock().unwrap().insert(base, entry.clone());
        Ok(entry)
    }
}

struct DashFeed {
    net: Net,
}

impl Provider for DashFeed {
    fn name(&self) -> &'static str {
        "hadash"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(20)
    }
    fn sample(&self, _: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let t = Target::parse(param.ok_or_else(|| anyhow!("the widget is not set up"))?)?;
        super::net::check_host(&t.host, t.port)?;
        let status = self.net.status(&t.clean_url(), &[]).ok();
        Ok(json!({ "host": t.display(), "reachable": status.is_some(), "status": status }))
    }
}

pub fn register(reg: &mut Registry) {
    let net = Net::default();
    let log: VoiceLog = Arc::default();
    reg.register_provider(Box::new(HaFeed { net: net.clone() }));
    reg.register_action_handler(Box::new(HaActions { net: net.clone() }));
    reg.register_provider(Box::new(VoiceFeed { net: net.clone(), log: log.clone() }));
    reg.register_action_handler(Box::new(VoiceAction { net: net.clone(), log }));
    reg.register_provider(Box::new(DashFeed { net }));
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;
    use crate::platform::MemSecretStore;
    use crate::platform::SecretStore;

    fn setup() -> (String, Arc<Mutex<Vec<String>>>, Registry, ProviderCtx, tempfile::TempDir) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let c2 = calls.clone();
        let base = serve(move |r| {
            if r.header("authorization") != Some("Bearer tok") && r.path != "/api/" {
                return status(401);
            }
            if r.path == "/api/" {
                return status(401);
            }
            if r.method == "POST" {
                c2.lock().unwrap().push(format!("{} {}", r.path, serde_json::from_str::<Value>(&r.body).map(|v| v.to_string()).unwrap_or_default()));
                if r.path == "/api/conversation/process" {
                    return json(json!({"response": {"speech": {"plain": {"speech": "Done, lights on"}}}}));
                }
                return json(json!([]));
            }
            match r.path.as_str() {
                "/api/states/light.kitchen" => json(json!({"state": "on", "attributes": {"friendly_name": "Kitchen", "brightness": 128}})),
                "/api/states/sensor.temp" => json(json!({"state": "21.5", "attributes": {"unit_of_measurement": "°C", "device_class": "temperature"}})),
                "/api/states/lock.door" => json(json!({"state": "locked", "attributes": {}})),
                _ => status(404),
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemSecretStore::new());
        secrets.set("ha_token", Some("tok".into())).unwrap();
        let ctx = ctx(dir.path(), secrets);
        let mut reg = Registry::new();
        register(&mut reg);
        (base, calls, reg, ctx, dir)
    }

    #[test]
    fn entities_are_read_and_missing_ones_marked() {
        let (base, _, reg, ctx, _d) = setup();
        let items = "light.kitchen|Lamp\nsensor.temp\nswitch.gone\nnot an entity\n../../etc";
        let v = reg.provider("ha").unwrap().sample(&ctx, Some(&format!("{base}|ha_token|{items}"))).unwrap();
        let e = v["entities"].as_array().unwrap();
        assert_eq!(e.len(), 3);
        assert_eq!((e[0]["label"].as_str(), e[0]["state"].as_str(), e[0]["brightness"].as_f64()), (Some("Lamp"), Some("on"), Some(50.0)));
        assert_eq!(e[1]["unit"], "°C");
        assert_eq!(e[2]["state"], "missing");
        let err = reg.provider("ha").unwrap().sample(&ctx, Some(&format!("{base}|nope|light.kitchen"))).unwrap_err();
        assert!(err.to_string().contains("not set") && !err.to_string().contains("tok"));
    }

    #[test]
    fn actions_are_validated_against_the_config() {
        let (base, calls, reg, ctx, _d) = setup();
        let h = reg.action_handler("ha.call").unwrap();
        let opts = |control: bool| {
            widget("ha", json!({"url": base, "token": "ha_token", "items": "light.kitchen\nlock.door\nsensor.temp", "control": control}))
        };
        h.handle(&ctx, &opts(true), "ha.call", &json!({"entity_id": "light.kitchen"})).unwrap();
        h.handle(&ctx, &opts(true), "ha.call", &json!({"entity_id": "lock.door", "op": "toggle"})).unwrap();
        let c = calls.lock().unwrap().clone();
        assert_eq!(c[0], "/api/services/light/toggle {\"entity_id\":\"light.kitchen\"}");
        assert_eq!(c[1], "/api/services/lock/unlock {\"entity_id\":\"lock.door\"}");
        // not configured, control off, sensor has no service, unknown op
        assert!(h.handle(&ctx, &opts(true), "ha.call", &json!({"entity_id": "light.other"})).is_err());
        assert!(h.handle(&ctx, &opts(false), "ha.call", &json!({"entity_id": "light.kitchen"})).is_err());
        assert!(h.handle(&ctx, &opts(true), "ha.call", &json!({"entity_id": "sensor.temp"})).is_err());
        assert!(h.handle(&ctx, &opts(true), "ha.call", &json!({"entity_id": "light.kitchen", "op": "reload"})).is_err());
        assert_eq!(calls.lock().unwrap().len(), 2);
    }

    #[test]
    fn voice_round_trip_is_shown_by_the_feed() {
        let (base, calls, reg, ctx, _d) = setup();
        let w = |control| widget("ha-voice", json!({"url": base, "token": "ha_token", "control": control, "language": "en"}));
        let h = reg.action_handler("ha.voice").unwrap();
        assert!(h.handle(&ctx, &w(false), "ha.voice", &json!({"text": "hi"})).is_err());
        assert!(h.handle(&ctx, &w(true), "ha.voice", &json!({"text": ""})).is_err());
        h.handle(&ctx, &w(true), "ha.voice", &json!({"text": "turn on the lights"})).unwrap();
        assert!(calls.lock().unwrap()[0].contains("\"language\":\"en\""));
        let v = reg.provider("ha-voice").unwrap().sample(&ctx, Some(&base)).unwrap();
        assert_eq!(v["reachable"], true);
        assert_eq!(v["last"]["reply"], "Done, lights on");
    }

    #[test]
    fn dashboard_reachability() {
        let (base, _, reg, ctx, _d) = setup();
        let p = reg.provider("hadash").unwrap();
        assert_eq!(p.sample(&ctx, Some(&base)).unwrap()["reachable"], true);
        assert_eq!(p.sample(&ctx, Some("http://127.0.0.1:1/")).unwrap()["reachable"], false);
        assert!(p.sample(&ctx, Some("http://169.254.169.254/")).is_err());
    }

    #[test]
    fn service_table_is_closed() {
        assert_eq!(service_for("cover.g", "toggle", "closed"), Some(("cover", "open_cover")));
        assert_eq!(service_for("script.x", "run", ""), Some(("script", "turn_on")));
        assert_eq!(service_for("homeassistant.restart", "toggle", ""), None);
        assert_eq!(service_for("climate.x", "toggle", ""), None);
    }
}
