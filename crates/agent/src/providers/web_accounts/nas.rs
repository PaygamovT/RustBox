//! Read-only TrueNAS JSON-RPC and Unraid GraphQL over verified HTTPS/TLS.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, ToSocketAddrs};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use super::{net, tls};
use crate::platform::{Provider, ProviderCtx, Registry};
use crate::providers::computer_apps::ws::WsClient;

const TIMEOUT: Duration = Duration::from_secs(3);
const MAX_BODY: usize = 4 * 1024 * 1024;

struct Nas;
pub fn register(reg: &mut Registry) {
    reg.register_provider(Box::new(Nas));
}

fn local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || v.is_loopback(),
        IpAddr::V6(v) => {
            v.is_loopback()
                || v.is_unique_local()
                || v.to_ipv4_mapped().is_some_and(|v| local(v.into()))
        }
    }
}

fn connect(target: &net::Target, certificate: &str) -> Result<tls::Stream> {
    if !target.https || target.userinfo.is_some() || target.path != "/" {
        bail!("Enter the NAS HTTPS address without a path or credentials");
    }
    let socket = (target.host.as_str(), target.port)
        .to_socket_addrs()?
        .find(|a| local(a.ip()))
        .ok_or_else(|| anyhow!("NAS must be on your local network"))?;
    let mode = if certificate == "system" {
        tls::Tls::Verify
    } else {
        let normalized = certificate.replace([':', ' '], "");
        let pin: [u8; 32] = hex::decode(normalized)
            .ok()
            .and_then(|v| v.try_into().ok())
            .ok_or_else(|| anyhow!("Enter a valid SHA-256 certificate fingerprint"))?;
        tls::Tls::Pinned(pin)
    };
    tls::connect_addr(&target.host, socket, mode, TIMEOUT)
}

fn authority(target: &net::Target) -> String {
    if target.host.contains(':') {
        format!("[{}]:{}", target.host, target.port)
    } else {
        format!("{}:{}", target.host, target.port)
    }
}

struct Rpc {
    ws: WsClient,
    id: u64,
    deadline: Instant,
}
impl Rpc {
    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.id += 1;
        self.ws.send_text(
            &json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params}).to_string(),
        )?;
        loop {
            let remaining = self
                .deadline
                .saturating_duration_since(Instant::now())
                .min(TIMEOUT);
            if remaining.is_zero() {
                bail!("NAS request timed out");
            }
            let reply: Value = serde_json::from_str(&self.ws.recv_text(remaining)?)?;
            if reply["id"].as_u64() != Some(self.id) {
                continue;
            }
            if !reply["error"].is_null() {
                bail!("NAS refused the read request");
            }
            return Ok(reply["result"].clone());
        }
    }
}

fn val(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or("").chars().take(180).collect()
}
fn number(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n| n.is_finite() && *n >= 0.0)
}
fn rows(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten().take(64)
}
fn item(name: impl Into<String>, value: impl Into<String>, detail: impl Into<String>) -> Value {
    json!({"name":name.into(), "value":value.into(), "detail":detail.into()})
}
fn bytes(v: f64) -> String {
    if v >= 1e12 {
        format!("{:.1} TB", v / 1e12)
    } else if v >= 1e9 {
        format!("{:.1} GB", v / 1e9)
    } else {
        format!("{:.0} MB", v / 1e6)
    }
}
fn space(used: Option<f64>, total: Option<f64>) -> String {
    match (used, total) {
        (Some(u), Some(t)) if t > 0.0 => {
            format!("{:.0}% · {} / {}", 100.0 * u / t, bytes(u), bytes(t))
        }
        _ => "Space unknown".into(),
    }
}
fn pool_rows(pools: &Value, datasets: &Value) -> Vec<Value> {
    rows(pools)
        .map(|p| {
            let name = val(p, "name");
            let dataset = rows(datasets).find(|d| d["name"].as_str() == Some(name.as_str()));
            let (used, total) = dataset
                .and_then(|d| {
                    Some((
                        number(&d["used"]["parsed"])?,
                        number(&d["available"]["parsed"])?,
                    ))
                })
                .map(|(u, a)| (Some(u), Some(u + a)))
                .unwrap_or_else(|| (number(&p["allocated"]), number(&p["size"])));
            item(name, val(p, "status"), space(used, total))
        })
        .collect()
}

fn truenas(
    target: &net::Target,
    stream: tls::Stream,
    user: &str,
    key: &str,
    show: &str,
) -> Result<Value> {
    let mut rpc = Rpc {
        ws: WsClient::handshake(stream, &authority(target), "/api/current", "")?,
        id: 0,
        deadline: Instant::now() + Duration::from_secs(7),
    };
    let login = rpc.call("auth.login_ex", json!([{"mechanism":"API_KEY_PLAIN","username":user,"api_key":key,"login_options":{"user_info":false}}]))?;
    if login["response_type"] != "SUCCESS" {
        bail!("NAS authentication failed");
    }
    let info = rpc.call("system.info", json!([]))?;
    let host = val(&info, "hostname");
    let version = val(&info, "version");
    let content = match show {
        "alerts" => {
            let alerts = rpc.call("alert.list", json!([]))?;
            rows(&alerts)
                .filter(|a| a["dismissed"] != true)
                .map(|a| item(val(a, "level"), "", val(a, "formatted")))
                .collect()
        }
        "disks" => {
            let disks = rpc.call(
                "disk.query",
                json!([[],{"select":["name","model","size","pool"]}]),
            )?;
            rows(&disks)
                .map(|d| {
                    item(
                        val(d, "name"),
                        number(&d["size"]).map(bytes).unwrap_or_default(),
                        format!("{} · {}", val(d, "model"), val(d, "pool")),
                    )
                })
                .collect()
        }
        "docker" => vec![item(
            "Docker",
            "Unraid",
            "This view is available for Unraid servers",
        )],
        _ => {
            let pools = rpc.call("pool.query", json!([]))?;
            let names: Vec<_> = rows(&pools).map(|p| val(p, "name")).collect();
            let datasets = rpc
                .call(
                    "pool.dataset.query",
                    json!([[ ["name","in",names] ],{"select":["name","used","available"]}]),
                )
                .unwrap_or(Value::Null);
            let mut content = pool_rows(&pools, &datasets);
            if show == "overview" {
                let healthy = rows(&pools).all(|p| p["healthy"] == true);
                let uptime = number(&info["uptime_seconds"]).unwrap_or(0.0);
                content.insert(
                    0,
                    item(
                        "System",
                        if healthy { "Healthy" } else { "Check pools" },
                        format!("{:.1} days up", uptime / 86400.0),
                    ),
                );
                if let Ok(alerts) = rpc.call("alert.list", json!([])) {
                    let count = rows(&alerts).filter(|a| a["dismissed"] != true).count();
                    content.push(item("Alerts", count.to_string(), ""));
                }
            } else if let Ok(boot) = rpc.call("boot.get_state", json!([])) {
                content.extend(pool_rows(&json!([boot]), &Value::Null));
            }
            content
        }
    };
    rpc.ws.close();
    Ok(json!({"host":host,"version":version,"rows":content}))
}

// A bounded HTTP/1.1 response on the already verified TLS connection. No redirects.
fn read_http(
    mut stream: tls::Stream,
    target: &net::Target,
    key: &str,
    query: &str,
) -> Result<Value> {
    if !key.bytes().all(|b| b.is_ascii_graphic()) {
        bail!("Invalid NAS API key");
    }
    let body = json!({"query":query}).to_string();
    write!(stream,"POST /graphql HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nAccept: application/json\r\nx-api-key: {}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",authority(target),key,body.len(),body)?;
    stream.flush()?;
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    let mut length = None;
    let mut chunked = false;
    let mut header_bytes = 0;
    reader.by_ref().take(8192).read_line(&mut head)?;
    if !head.starts_with("HTTP/1.1 200 ") && !head.starts_with("HTTP/1.0 200 ") {
        bail!("NAS did not accept the query");
    }
    loop {
        head.clear();
        let n = reader.by_ref().take(8192).read_line(&mut head)?;
        header_bytes += n;
        if n == 0 || header_bytes > 32768 {
            bail!("Invalid NAS response");
        }
        if head == "\r\n" {
            break;
        }
        if let Some((name, value)) = head.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse::<usize>().ok();
            }
            if name.eq_ignore_ascii_case("transfer-encoding") {
                chunked = value.trim().eq_ignore_ascii_case("chunked");
            }
        }
    }
    let mut body = Vec::new();
    if chunked {
        loop {
            head.clear();
            reader.by_ref().take(128).read_line(&mut head)?;
            let n = usize::from_str_radix(head.split(';').next().unwrap_or("").trim(), 16)?;
            if n == 0 {
                break;
            }
            if n > MAX_BODY - body.len() {
                bail!("NAS response too large");
            }
            let start = body.len();
            body.resize(start + n, 0);
            reader.read_exact(&mut body[start..])?;
            let mut end = [0; 2];
            reader.read_exact(&mut end)?;
            if end != *b"\r\n" {
                bail!("Invalid NAS response");
            }
        }
    } else if let Some(n) = length {
        if n > MAX_BODY {
            bail!("NAS response too large");
        }
        body.resize(n, 0);
        reader.read_exact(&mut body)?;
    } else {
        reader.take((MAX_BODY + 1) as u64).read_to_end(&mut body)?;
    }
    if body.len() > MAX_BODY {
        bail!("NAS response too large");
    }
    Ok(serde_json::from_slice(&body)?)
}

fn unraid(target: &net::Target, stream: tls::Stream, key: &str, show: &str) -> Result<Value> {
    let disk = "name status temp numErrors size fsSize fsUsed isSpinning rotational";
    let mut query = format!("{{ info {{ os {{ hostname uptime }} versions {{ core {{ unraid }} }} }} array {{ state parityCheckStatus {{ status progress errors }} parities {{ {disk} }} disks {{ {disk} }} caches {{ {disk} }} }}");
    if show == "alerts" || show == "overview" {
        query.push_str(" notifications { overview { unread { info warning alert } } warningsAndAlerts { subject title description importance timestamp } }");
    }
    if show == "docker" {
        query.push_str(" docker { containers { names state status autoStart } }");
    }
    query.push('}');
    let reply = read_http(stream, target, key, &query)?;
    let data = &reply["data"];
    if !data.is_object() {
        bail!("Unraid query failed. Check the server and key permissions");
    }
    let info = &data["info"];
    let array = &data["array"];
    let mut content = Vec::new();
    match show {
        "alerts" => content.extend(
            rows(&data["notifications"]["warningsAndAlerts"])
                .map(|a| item(val(a, "title"), val(a, "importance"), val(a, "description"))),
        ),
        "docker" => content.extend(rows(&data["docker"]["containers"]).map(|d| {
            let name = d["names"]
                .as_array()
                .and_then(|n| n.first())
                .and_then(Value::as_str)
                .unwrap_or("");
            item(
                name.trim_start_matches('/'),
                val(d, "state"),
                val(d, "status"),
            )
        })),
        "disks" => {
            for group in ["parities", "disks", "caches"] {
                content.extend(rows(&array[group]).map(|d| {
                    item(
                        val(d, "name"),
                        number(&d["temp"])
                            .map(|n| format!("{n:.0} °C"))
                            .unwrap_or_default(),
                        val(d, "status"),
                    )
                }));
            }
        }
        _ => {
            content.push(item(
                "Array",
                val(array, "state"),
                val(&array["parityCheckStatus"], "status"),
            ));
            for group in ["disks", "caches"] {
                let disks: Vec<_> = rows(&array[group]).collect();
                if !disks.is_empty() {
                    let used = disks.iter().filter_map(|d| number(&d["fsUsed"])).sum();
                    let total = disks.iter().filter_map(|d| number(&d["fsSize"])).sum();
                    content.push(item(
                        group,
                        format!("{} disks", disks.len()),
                        space(Some(used), Some(total)),
                    ));
                }
            }
            if show == "overview" {
                let unread = &data["notifications"]["overview"]["unread"];
                let count: u64 = ["info", "warning", "alert"]
                    .iter()
                    .filter_map(|k| unread[*k].as_u64())
                    .sum();
                content.push(item("Alerts", count.to_string(), ""));
            }
        }
    }
    Ok(
        json!({"host":val(&info["os"],"hostname"),"version":val(&info["versions"]["core"],"unraid"),"rows":content}),
    )
}

impl Provider for Nas {
    fn name(&self) -> &'static str {
        "truenas"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(60)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let p = net::parts(param, 6)?;
        let target = net::Target::parse(p[1])?;
        let key = net::require_secret(&ctx.secrets, p[3])?;
        let stream = connect(&target, p[4])?;
        let result = match p[0] {
            "truenas" => truenas(&target, stream, p[2], &key, p[5]),
            "unraid" => unraid(&target, stream, &key, p[5]),
            _ => bail!("Unknown NAS type"),
        };
        // Do not publish TLS/RPC server messages or credentials.
        result.map_err(|_| {
            anyhow!("NAS connection or read failed. Check certificate, API key and permissions.")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pool_space_uses_dataset_when_available() {
        let p = json!([{"name":"tank","status":"ONLINE","size":100,"allocated":20}]);
        let d = json!([{"name":"tank","used":{"parsed":80},"available":{"parsed":20}}]);
        assert!(pool_rows(&p, &d)[0]["detail"]
            .as_str()
            .unwrap()
            .starts_with("80%"));
    }
    #[test]
    fn only_local_addresses() {
        assert!(local("192.168.0.3".parse().unwrap()));
        assert!(!local("8.8.8.8".parse().unwrap()));
        assert!(!local("169.254.169.254".parse().unwrap()));
    }
}
