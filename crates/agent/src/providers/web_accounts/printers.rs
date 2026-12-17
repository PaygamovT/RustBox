//! 3D printers: `klipper` (Moonraker), `octoprint` and `bambu` (MQTT over TLS on the LAN).
//! All three answer the same shape:
//! `{state, progress 0..1, file, remaining_s, eta (unix s), layer, total_layers, temps: [{label, cur, target}]}`.

use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use super::mqtt::{Conn, Opts, Packet};
use super::net::{is_loopback_host, parts, require_secret, secret, Net, Target};
use super::tls::Tls;
use crate::platform::{Provider, ProviderCtx, Registry};

fn temp(label: &str, cur: Option<f64>, target: Option<f64>) -> Option<Value> {
    Some(json!({ "label": label, "cur": cur?, "target": target.unwrap_or(0.0) }))
}

fn finish(state: &str, progress: Option<f64>, file: &str, remaining: Option<f64>, layer: (Option<u64>, Option<u64>), temps: Vec<Value>, now_s: i64) -> Value {
    json!({
        "state": state,
        "progress": progress.map(|p| p.clamp(0.0, 1.0)),
        "file": file,
        "remaining_s": remaining,
        "eta": remaining.map(|r| now_s + r as i64),
        "layer": layer.0,
        "total_layers": layer.1,
        "temps": temps,
    })
}

// ---------------------------------------------------------------- klipper

struct Klipper {
    net: Net,
}

pub fn shape_klipper(status: &Value, now_s: i64) -> Value {
    let ps = &status["print_stats"];
    let progress = status["virtual_sdcard"]["progress"].as_f64();
    let dur = ps["print_duration"].as_f64().unwrap_or(0.0);
    let remaining = match progress {
        Some(p) if p > 0.01 && p < 1.0 && dur > 0.0 => Some(dur * (1.0 - p) / p),
        Some(p) if p >= 1.0 => Some(0.0),
        _ => None,
    };
    let mut temps = Vec::new();
    for (i, key) in ["extruder", "extruder1", "extruder2", "extruder3"].iter().enumerate() {
        if status[*key].is_object() {
            let label = if i == 0 { "Nozzle".to_string() } else { format!("Tool {}", i + 1) };
            temps.extend(temp(&label, status[*key]["temperature"].as_f64(), status[*key]["target"].as_f64()));
        }
    }
    if status["heater_bed"].is_object() {
        temps.extend(temp("Bed", status["heater_bed"]["temperature"].as_f64(), status["heater_bed"]["target"].as_f64()));
    }
    finish(
        ps["state"].as_str().unwrap_or("unknown"),
        progress,
        ps["filename"].as_str().unwrap_or(""),
        remaining,
        (ps["info"]["current_layer"].as_u64(), ps["info"]["total_layer"].as_u64()),
        temps,
        now_s,
    )
}

impl Provider for Klipper {
    fn name(&self) -> &'static str {
        "klipper"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(5)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let p = parts(param, 2)?;
        let t = Target::parse(p[0])?;
        let base = t.clean_url().trim_end_matches('/').to_string();
        let key = secret(&ctx.secrets, p[1]);
        let headers: Vec<(&str, &str)> = key.as_deref().map(|k| vec![("X-Api-Key", k)]).unwrap_or_default();
        let url = format!("{base}/printer/objects/query?print_stats&virtual_sdcard&display_status&heater_bed&extruder&extruder1&extruder2&extruder3");
        let v = self.net.get_json(&url, &headers)?;
        let status = &v["result"]["status"];
        if !status.is_object() {
            bail!("unexpected answer from Moonraker");
        }
        Ok(shape_klipper(status, (ctx.clock.now_ms() / 1000) as i64))
    }
}

// ---------------------------------------------------------------- octoprint

struct Octo {
    net: Net,
}

pub fn shape_octoprint(job: &Value, printer: Option<&Value>, now_s: i64) -> Value {
    let state = job["state"].as_str().unwrap_or("unknown").to_string();
    let progress = job["progress"]["completion"].as_f64().map(|c| c / 100.0);
    let remaining = job["progress"]["printTimeLeft"].as_f64();
    let mut temps = Vec::new();
    if let Some(p) = printer {
        let t = &p["temperature"];
        for (k, label) in [("tool0", "Nozzle"), ("tool1", "Tool 2"), ("bed", "Bed"), ("chamber", "Chamber")] {
            if t[k].is_object() {
                temps.extend(temp(label, t[k]["actual"].as_f64(), t[k]["target"].as_f64()));
            }
        }
    }
    finish(&state, progress, job["job"]["file"]["name"].as_str().unwrap_or(""), remaining, (None, None), temps, now_s)
}

impl Provider for Octo {
    fn name(&self) -> &'static str {
        "octoprint"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(5)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let p = parts(param, 2)?;
        let t = Target::parse(p[0])?;
        let base = t.clean_url().trim_end_matches('/').to_string();
        let key = require_secret(&ctx.secrets, p[1])?;
        let h = [("X-Api-Key", key.as_str())];
        let job = self.net.get_json(&format!("{base}/api/job"), &h)?;
        // 409 when the printer is not connected: the job alone is still worth showing
        let printer = self.net.get_json(&format!("{base}/api/printer"), &h).ok();
        Ok(shape_octoprint(&job, printer.as_ref(), (ctx.clock.now_ms() / 1000) as i64))
    }
}

// ---------------------------------------------------------------- bambu

struct Bambu;

pub fn shape_bambu(print: &Value, now_s: i64) -> Value {
    let state = print["gcode_state"].as_str().unwrap_or("unknown").to_ascii_lowercase();
    let remaining = print["mc_remaining_time"].as_f64().map(|m| m * 60.0);
    let mut temps = Vec::new();
    temps.extend(temp("Nozzle", print["nozzle_temper"].as_f64(), print["nozzle_target_temper"].as_f64()));
    temps.extend(temp("Bed", print["bed_temper"].as_f64(), print["bed_target_temper"].as_f64()));
    if let Some(c) = print["chamber_temper"].as_f64().filter(|c| *c > 0.0) {
        temps.push(json!({ "label": "Chamber", "cur": c, "target": 0.0 }));
    }
    let file = print["subtask_name"].as_str().filter(|s| !s.is_empty()).or(print["gcode_file"].as_str()).unwrap_or("");
    finish(
        &state,
        print["mc_percent"].as_f64().map(|p| p / 100.0),
        file,
        if state == "running" || state == "pause" { remaining } else { None },
        (print["layer_num"].as_u64(), print["total_layer_num"].as_u64()),
        temps,
        now_s,
    )
}

/// `host` or `mqtt://host[:port]` (plain, loopback only: for tests) -> `(host, port, tls)`.
fn bambu_target(h: &str) -> Result<(String, u16, Tls)> {
    let h = h.trim();
    if let Some(rest) = h.strip_prefix("mqtt://") {
        let (host, port) = rest.rsplit_once(':').map_or((rest, 1883), |(a, b)| (a, b.parse().unwrap_or(1883)));
        if !is_loopback_host(host) {
            bail!("plain MQTT is only allowed for localhost");
        }
        return Ok((host.to_string(), port, Tls::None));
    }
    let host = h.strip_prefix("mqtts://").unwrap_or(h);
    let (host, port) = host.rsplit_once(':').filter(|(a, _)| !a.contains(':')).map_or((host, 8883), |(a, b)| (a, b.parse().unwrap_or(8883)));
    if host.is_empty() {
        bail!("no printer address");
    }
    Ok((host.to_string(), port, Tls::AnyCert))
}

impl Provider for Bambu {
    fn name(&self) -> &'static str {
        "bambu"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(10)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let p = parts(param, 3)?;
        let (host, port, tls) = bambu_target(p[0])?;
        let serial = p[1].trim();
        if serial.is_empty() || !serial.chars().all(|c| c.is_ascii_alphanumeric()) {
            bail!("the serial number must be letters and digits");
        }
        let code = require_secret(&ctx.secrets, p[2])?;
        let mut c = Conn::connect(
            &Opts { host: &host, port, tls, user: Some("bblp"), pass: Some(&code), client_id: "rustbox", keepalive: 30 },
            Duration::from_secs(5),
        )?;
        let report = format!("device/{serial}/report");
        c.subscribe(std::slice::from_ref(&report))?;
        c.publish(&format!("device/{serial}/request"), br#"{"pushing":{"sequence_id":"0","command":"pushall"}}"#, false)?;
        let deadline = Instant::now() + Duration::from_secs(6);
        let mut merged = json!({});
        while Instant::now() < deadline {
            let Some(pk) = c.next(Duration::from_millis(500))? else { continue };
            if let Packet::Publish { topic, payload } = pk {
                if topic != report {
                    continue;
                }
                if let Ok(v) = serde_json::from_slice::<Value>(&payload) {
                    if let Some(o) = v["print"].as_object() {
                        for (k, val) in o {
                            merged[k] = val.clone();
                        }
                        if merged["gcode_state"].is_string() && merged["nozzle_temper"].is_number() {
                            break;
                        }
                    }
                }
            }
        }
        c.disconnect();
        if !merged["gcode_state"].is_string() {
            return Err(anyhow!("the printer did not answer"));
        }
        Ok(shape_bambu(&merged, (ctx.clock.now_ms() / 1000) as i64))
    }
}

pub fn register(reg: &mut Registry) {
    let net = Net::default();
    reg.register_provider(Box::new(Klipper { net: net.clone() }));
    reg.register_provider(Box::new(Octo { net }));
    reg.register_provider(Box::new(Bambu));
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;
    use crate::platform::{MemSecretStore, SecretStore};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;

    fn setup() -> (Registry, crate::platform::ProviderCtx, tempfile::TempDir, Arc<MemSecretStore>) {
        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemSecretStore::new());
        let c = ctx(dir.path(), secrets.clone());
        let mut reg = Registry::new();
        register(&mut reg);
        (reg, c, dir, secrets)
    }

    #[test]
    fn klipper_progress_eta_and_tools() {
        let base = serve(|r| {
            assert!(r.path.starts_with("/printer/objects/query?"));
            json(json!({"result": {"status": {
                "print_stats": {"state": "printing", "filename": "benchy.gcode", "print_duration": 600.0, "info": {"current_layer": 12, "total_layer": 100}},
                "virtual_sdcard": {"progress": 0.25},
                "extruder": {"temperature": 215.2, "target": 220.0}, "extruder1": {"temperature": 30.0, "target": 0.0},
                "heater_bed": {"temperature": 59.9, "target": 60.0}
            }}}))
        });
        let (reg, c, _d, _s) = setup();
        let v = reg.provider("klipper").unwrap().sample(&c, Some(&format!("{base}|klipper_key"))).unwrap();
        assert_eq!((v["state"].as_str(), v["file"].as_str(), v["layer"].as_u64(), v["total_layers"].as_u64()), (Some("printing"), Some("benchy.gcode"), Some(12), Some(100)));
        assert_eq!(v["remaining_s"], 1800.0);
        assert_eq!(v["eta"], 1_800_000_000i64 + 1800);
        assert_eq!(v["temps"].as_array().unwrap().len(), 3);
        assert_eq!(v["temps"][1]["label"], "Tool 2");
    }

    #[test]
    fn klipper_sends_the_api_key_only_when_stored() {
        let base = serve(|r| {
            let ok = r.header("x-api-key") == Some("sek");
            json(json!({"result": {"status": {"print_stats": {"state": if ok { "standby" } else { "no key" }}}}}))
        });
        let (reg, c, _d, s) = setup();
        let p = reg.provider("klipper").unwrap();
        assert_eq!(p.sample(&c, Some(&format!("{base}|k"))).unwrap()["state"], "no key");
        s.set("k", Some("sek".into())).unwrap();
        assert_eq!(p.sample(&c, Some(&format!("{base}|k"))).unwrap()["state"], "standby");
    }

    #[test]
    fn octoprint_job_and_temperatures() {
        let base = serve(|r| {
            if r.header("x-api-key") != Some("oct") {
                return status(403);
            }
            match r.path.as_str() {
                "/api/job" => json(json!({"state": "Printing", "job": {"file": {"name": "part.gcode"}}, "progress": {"completion": 42.0, "printTimeLeft": 3600}})),
                "/api/printer" => json(json!({"temperature": {"tool0": {"actual": 200.0, "target": 205.0}, "bed": {"actual": 60.0, "target": 60.0}}})),
                _ => status(404),
            }
        });
        let (reg, c, _d, s) = setup();
        s.set("octo", Some("oct".into())).unwrap();
        let p = reg.provider("octoprint").unwrap();
        let v = p.sample(&c, Some(&format!("{base}|octo"))).unwrap();
        assert_eq!((v["progress"].as_f64(), v["remaining_s"].as_f64(), v["file"].as_str()), (Some(0.42), Some(3600.0), Some("part.gcode")));
        assert_eq!(v["temps"][1]["label"], "Bed");
        assert!(p.sample(&c, Some(&format!("{base}|missing"))).is_err());
    }

    /// Fake Bambu printer: plain MQTT on loopback.
    fn mqtt_printer(user_ok: bool) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    let n = s.read(&mut buf).unwrap_or(0);
                    let connect = String::from_utf8_lossy(&buf[..n]).to_string();
                    if !user_ok || !connect.contains("bblp") || !connect.contains("12345678") {
                        let _ = s.write_all(&[0x20, 2, 0, 5]);
                        return;
                    }
                    let _ = s.write_all(&[0x20, 2, 0, 0]);
                    // wait for SUBSCRIBE + PUBLISH (pushall), then report
                    let _ = s.read(&mut buf);
                    let report = json!({"print": {"gcode_state": "RUNNING", "mc_percent": 50, "mc_remaining_time": 30, "layer_num": 5, "total_layer_num": 50,
                        "nozzle_temper": 210.0, "nozzle_target_temper": 215.0, "bed_temper": 55.0, "bed_target_temper": 55.0, "subtask_name": "Gear"}}).to_string();
                    let pk = super::super::mqtt::publish_packet("device/SN01/report", report.as_bytes(), false);
                    let _ = s.write_all(&pk);
                    std::thread::sleep(Duration::from_millis(300));
                });
            }
        });
        port
    }

    #[test]
    fn bambu_report_over_mqtt() {
        let (reg, c, _d, s) = setup();
        s.set("code", Some("12345678".into())).unwrap();
        let p = reg.provider("bambu").unwrap();
        let port = mqtt_printer(true);
        let v = p.sample(&c, Some(&format!("mqtt://127.0.0.1:{port}|SN01|code"))).unwrap();
        assert_eq!((v["state"].as_str(), v["progress"].as_f64(), v["file"].as_str()), (Some("running"), Some(0.5), Some("Gear")));
        assert_eq!(v["remaining_s"], 1800.0);
        assert_eq!(v["layer"], 5);
        let port = mqtt_printer(false);
        let e = p.sample(&c, Some(&format!("mqtt://127.0.0.1:{port}|SN01|code"))).unwrap_err().to_string();
        assert!(e.contains("refused") && !e.contains("12345678"));
        assert!(p.sample(&c, Some("mqtt://192.168.1.5|SN01|code")).is_err(), "plain MQTT off loopback");
        assert!(p.sample(&c, Some("mqtt://127.0.0.1:1|SN 01|code")).is_err());
        assert!(p.sample(&c, Some("169.254.169.254|SN01|code")).is_err());
    }

    #[test]
    fn bambu_targets() {
        assert_eq!(bambu_target("192.168.1.9").unwrap(), ("192.168.1.9".into(), 8883, Tls::AnyCert));
        assert_eq!(bambu_target("mqtts://printer.lan:9000").unwrap().1, 9000);
        assert!(bambu_target("mqtt://10.0.0.2").is_err());
    }
}
