//! Docker Engine API client (also Podman's Docker-compatible socket) and the `sys-docker` feed.
//!
//! Transport: the Windows named pipe `\\.\pipe\docker_engine`, the Unix socket `/var/run/docker.sock`
//! (or `$DOCKER_HOST` = `unix://...` / `tcp://host:port`). The wire protocol is plain HTTP/1.1 with
//! `Connection: close`, implemented here (no extra dependency); tests run it against a fake server
//! on a loopback TCP port.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};

pub trait Conn: Read + Write + Send {}
impl<T: Read + Write + Send> Conn for T {}

/// Where the engine listens.
#[derive(Debug, Clone, PartialEq)]
pub enum Endpoint {
    Pipe(String),
    Unix(String),
    Tcp(String),
}

impl Endpoint {
    /// Endpoint from `$DOCKER_HOST` or the platform default.
    pub fn detect() -> Endpoint {
        match std::env::var("DOCKER_HOST") {
            Ok(h) if !h.trim().is_empty() => Endpoint::parse(h.trim()),
            _ if cfg!(windows) => Endpoint::Pipe(r"\\.\pipe\docker_engine".into()),
            _ => Endpoint::Unix("/var/run/docker.sock".into()),
        }
    }

    pub fn parse(h: &str) -> Endpoint {
        if let Some(p) = h.strip_prefix("unix://") {
            Endpoint::Unix(p.into())
        } else if let Some(p) = h.strip_prefix("npipe://") {
            Endpoint::Pipe(p.replace('/', "\\"))
        } else if let Some(p) = h.strip_prefix("tcp://") {
            Endpoint::Tcp(p.trim_end_matches('/').into())
        } else {
            Endpoint::Tcp(h.into())
        }
    }

    fn connect(&self) -> std::io::Result<Box<dyn Conn>> {
        match self {
            #[cfg(windows)]
            Endpoint::Pipe(p) => Ok(Box::new(
                std::fs::OpenOptions::new().read(true).write(true).open(p)?,
            )),
            #[cfg(unix)]
            Endpoint::Unix(p) => {
                let s = std::os::unix::net::UnixStream::connect(p)?;
                s.set_read_timeout(Some(Duration::from_secs(8)))?;
                Ok(Box::new(s))
            }
            Endpoint::Tcp(a) => {
                let addr = a.trim_start_matches("http://");
                let s = std::net::TcpStream::connect(addr)?;
                s.set_read_timeout(Some(Duration::from_secs(8)))?;
                Ok(Box::new(s))
            }
            #[allow(unreachable_patterns)]
            _ => Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "endpoint not supported on this OS",
            )),
        }
    }
}

/// Parsed HTTP response.
#[derive(Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Decodes one complete HTTP/1.x response (`Connection: close`, so the body ends at EOF unless a
/// length or chunking is given).
pub fn parse_response(raw: &[u8]) -> Result<Response> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| anyhow!("incomplete HTTP response"))?;
    let head = std::str::from_utf8(&raw[..split]).context("non-UTF-8 HTTP header")?;
    let mut lines = head.split("\r\n");
    let status: u16 = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| anyhow!("bad HTTP status line"))?;
    let mut chunked = false;
    let mut length = None;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "transfer-encoding" if v.to_ascii_lowercase().contains("chunked") => chunked = true,
                "content-length" => length = v.trim().parse::<usize>().ok(),
                _ => {}
            }
        }
    }
    let rest = &raw[split + 4..];
    let body = if chunked {
        decode_chunked(rest)?
    } else if let Some(n) = length {
        rest[..n.min(rest.len())].to_vec()
    } else {
        rest.to_vec()
    };
    Ok(Response { status, body })
}

fn decode_chunked(mut data: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let eol = data
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or_else(|| anyhow!("bad chunk"))?;
        let size = std::str::from_utf8(&data[..eol])?
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let n = usize::from_str_radix(size, 16).context("bad chunk size")?;
        data = &data[eol + 2..];
        if n == 0 {
            return Ok(out);
        }
        if data.len() < n + 2 {
            bail!("truncated chunk");
        }
        out.extend_from_slice(&data[..n]);
        data = &data[n + 2..];
    }
}

/// Engine client.
pub struct Docker {
    pub endpoint: Endpoint,
}

impl Docker {
    pub fn request(&self, method: &str, path: &str) -> Result<Response> {
        let mut c = self.endpoint.connect().context("Docker is not running")?;
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: docker\r\nUser-Agent: rustbox\r\nAccept: application/json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        c.write_all(req.as_bytes())?;
        c.flush()?;
        let mut raw = Vec::new();
        let mut buf = [0u8; 16384];
        loop {
            match c.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => raw.extend_from_slice(&buf[..n]),
                Err(e) if !raw.is_empty() && e.kind() != std::io::ErrorKind::Interrupted => {
                    // a named pipe reports a broken pipe when the server closes after the reply
                    break;
                }
                Err(e) => return Err(e.into()),
            }
            if raw.len() > 16 << 20 {
                bail!("response too large");
            }
        }
        parse_response(&raw)
    }

    fn get_json(&self, path: &str) -> Result<Value> {
        let r = self.request("GET", path)?;
        if r.status != 200 {
            bail!("Docker answered {}", r.status);
        }
        Ok(serde_json::from_slice(&r.body)?)
    }

    pub fn list(&self) -> Result<Vec<Value>> {
        match self.get_json("/containers/json?all=true")? {
            Value::Array(a) => Ok(a),
            _ => bail!("unexpected container list"),
        }
    }

    pub fn stats(&self, id: &str) -> Result<Value> {
        self.get_json(&format!("/containers/{id}/stats?stream=false&one-shot=true"))
    }

    /// `start`, `stop` or `restart`.
    pub fn control(&self, id: &str, op: &str) -> Result<()> {
        let q = if op == "start" { "" } else { "?t=5" };
        let r = self.request("POST", &format!("/containers/{id}/{op}{q}"))?;
        match r.status {
            204 | 304 => Ok(()),
            404 => bail!("no such container"),
            s => {
                let msg = serde_json::from_slice::<Value>(&r.body)
                    .ok()
                    .and_then(|v| v["message"].as_str().map(str::to_string))
                    .unwrap_or_else(|| format!("Docker answered {s}"));
                bail!("{msg}")
            }
        }
    }
}

/// Container row for the feed (without stats).
pub fn container_row(c: &Value) -> Value {
    let id = c["Id"].as_str().unwrap_or("");
    let name = c["Names"][0]
        .as_str()
        .unwrap_or(&id[..id.len().min(12)])
        .trim_start_matches('/');
    let status = c["Status"].as_str().unwrap_or("");
    let health = if status.contains("(unhealthy)") {
        "unhealthy"
    } else if status.contains("(healthy)") {
        "healthy"
    } else if status.contains("health: starting") {
        "starting"
    } else {
        ""
    };
    json!({
        "id": id,
        "name": name,
        "image": c["Image"].as_str().unwrap_or(""),
        "project": c["Labels"]["com.docker.compose.project"].as_str().unwrap_or(""),
        "state": c["State"].as_str().unwrap_or("unknown"),
        "health": health,
        "status": status,
    })
}

/// Raw CPU counters of one stats reply: `(container total ns, system ns, online cpus)`.
pub fn cpu_counters(s: &Value) -> Option<(f64, f64, f64)> {
    let total = s["cpu_stats"]["cpu_usage"]["total_usage"].as_f64()?;
    let system = s["cpu_stats"]["system_cpu_usage"].as_f64().unwrap_or(0.0);
    let cpus = s["cpu_stats"]["online_cpus"].as_f64().unwrap_or(1.0).max(1.0);
    Some((total, system, cpus))
}

/// CPU percent between two counter readings (Docker CLI formula).
pub fn cpu_percent(prev: (f64, f64, f64), now: (f64, f64, f64)) -> Option<f64> {
    let dc = now.0 - prev.0;
    let ds = now.1 - prev.1;
    (dc >= 0.0 && ds > 0.0).then(|| dc / ds * now.2 * 100.0)
}

/// Memory in use as `docker stats` shows it (usage minus page cache).
pub fn mem_used(s: &Value) -> Option<u64> {
    let m = &s["memory_stats"];
    let usage = m["usage"].as_u64()?;
    let cache = m["stats"]["inactive_file"]
        .as_u64()
        .or_else(|| m["stats"]["cache"].as_u64())
        .unwrap_or(0);
    Some(usage.saturating_sub(cache))
}

pub fn mem_text(b: u64) -> String {
    let mb = b as f64 / 1048576.0;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{mb:.0} MB")
    }
}

/// Feed sampler: keeps the previous CPU counters per container.
pub struct Sampler {
    pub docker: Docker,
    prev: Mutex<HashMap<String, (f64, f64, f64)>>,
    /// Container ids of the last listing (the only ones actions may touch).
    pub known: Mutex<Vec<String>>,
}

impl Sampler {
    pub fn new(endpoint: Endpoint) -> Self {
        Sampler {
            docker: Docker { endpoint },
            prev: Mutex::default(),
            known: Mutex::default(),
        }
    }

    pub fn sample(&self) -> Value {
        let list = match self.docker.list() {
            Ok(l) => l,
            Err(e) => {
                self.known.lock().unwrap().clear();
                let msg = if format!("{e:#}").contains("not running") {
                    "Docker is not running".to_string()
                } else {
                    format!("{e:#}")
                };
                return json!({"available": false, "error": msg, "containers": []});
            }
        };
        let mut rows: Vec<Value> = list.iter().map(container_row).collect();
        *self.known.lock().unwrap() = rows
            .iter()
            .filter_map(|r| r["id"].as_str().map(str::to_string))
            .collect();
        // Stats of the running containers, a few at a time (each call takes ~1 s on the engine).
        let running: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r["state"] == "running")
            .map(|(i, _)| i)
            .take(16)
            .collect();
        let stats: Vec<(usize, Option<Value>)> = std::thread::scope(|sc| {
            let hs: Vec<_> = running
                .iter()
                .map(|&i| {
                    let id = rows[i]["id"].as_str().unwrap_or("").to_string();
                    let d = &self.docker;
                    sc.spawn(move || (i, d.stats(&id).ok()))
                })
                .collect();
            hs.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let mut prev = self.prev.lock().unwrap();
        prev.retain(|id, _| rows.iter().any(|r| r["id"] == id.as_str()));
        for (i, s) in stats {
            let Some(s) = s else { continue };
            let id = rows[i]["id"].as_str().unwrap_or("").to_string();
            if let Some(now) = cpu_counters(&s) {
                let cpu = prev.get(&id).and_then(|p| cpu_percent(*p, now));
                rows[i]["cpu"] = json!(cpu.map(|c| (c * 10.0).round() / 10.0));
                prev.insert(id, now);
            }
            if let Some(m) = mem_used(&s) {
                rows[i]["mem"] = json!(mem_text(m));
                rows[i]["mem_bytes"] = json!(m);
            }
        }
        json!({"available": true, "error": null, "containers": rows})
    }
}

/// Container ids are hex; anything else never reaches the engine.
pub fn valid_id(id: &str) -> bool {
    (12..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn endpoint_parsing() {
        assert_eq!(Endpoint::parse("unix:///var/run/docker.sock"), Endpoint::Unix("/var/run/docker.sock".into()));
        assert_eq!(Endpoint::parse("tcp://127.0.0.1:2375"), Endpoint::Tcp("127.0.0.1:2375".into()));
        assert_eq!(Endpoint::parse("npipe:////./pipe/docker_engine"), Endpoint::Pipe(r"\\.\pipe\docker_engine".into()));
    }

    #[test]
    fn http_decoding() {
        let r = parse_response(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhelloEXTRA").unwrap();
        assert_eq!((r.status, r.body.as_slice()), (200, &b"hello"[..]));
        let r = parse_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=1\r\nde\r\n0\r\n\r\n").unwrap();
        assert_eq!(r.body, b"abcde");
        let r = parse_response(b"HTTP/1.0 404 Not Found\r\n\r\n{\"message\":\"x\"}").unwrap();
        assert_eq!(r.status, 404);
        assert!(parse_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n").is_err());
        assert!(parse_response(b"nonsense").is_err());
    }

    #[test]
    fn cpu_and_memory_math() {
        let a = (1_000_000_000.0, 10_000_000_000.0, 4.0);
        let b = (1_100_000_000.0, 10_400_000_000.0, 4.0);
        let p = cpu_percent(a, b).unwrap();
        assert!((p - 100.0).abs() < 1e-6, "{p}");
        assert_eq!(cpu_percent(b, a), None);
        let s = json!({"memory_stats":{"usage": 300_000_000u64, "stats":{"inactive_file": 100_000_000u64}}});
        assert_eq!(mem_used(&s), Some(200_000_000));
        assert_eq!(mem_text(200 << 20), "200 MB");
        assert_eq!(mem_text(3 << 30), "3.0 GB");
        assert!(valid_id("0123456789ab") && !valid_id("../../etc") && !valid_id("abc"));
    }

    #[test]
    fn row_from_engine_json() {
        let c = json!({"Id":"abcdef0123456789","Names":["/web"],"Image":"nginx:1.27","State":"running",
            "Status":"Up 2 hours (unhealthy)","Labels":{"com.docker.compose.project":"shop"}});
        let r = container_row(&c);
        assert_eq!(r["name"], "web");
        assert_eq!(r["project"], "shop");
        assert_eq!(r["health"], "unhealthy");
        assert_eq!(container_row(&json!({"Id":"abc","State":"exited","Status":"Exited (0) 1 day ago"}))["health"], "");
    }

    /// Serves canned replies by `METHOD path` on a loopback port, one connection per request.
    fn fake_engine(routes: Vec<(&'static str, &'static str, String)>) -> (String, std::sync::mpsc::Receiver<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let first = req.lines().next().unwrap_or("").to_string();
                let _ = tx.send(first.clone());
                let reply = routes
                    .iter()
                    .find(|(m, p, _)| first.starts_with(&format!("{m} {p}")))
                    .map(|(_, _, r)| r.clone())
                    .unwrap_or_else(|| "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".into());
                let _ = s.write_all(reply.as_bytes());
            }
        });
        (addr, rx)
    }

    fn ok(body: &str) -> String {
        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len())
    }

    #[test]
    fn feed_against_fake_engine() {
        let list = r#"[{"Id":"aaaaaaaaaaaa1111","Names":["/web"],"Image":"nginx","State":"running","Status":"Up 1 hour (healthy)","Labels":{}},
                       {"Id":"bbbbbbbbbbbb2222","Names":["/db"],"Image":"pg","State":"exited","Status":"Exited (0) 2 days ago","Labels":{"com.docker.compose.project":"shop"}}]"#;
        let stats = r#"{"cpu_stats":{"cpu_usage":{"total_usage":1000},"system_cpu_usage":10000,"online_cpus":2},"memory_stats":{"usage":157286400,"stats":{"inactive_file":52428800}}}"#;
        let (addr, _rx) = fake_engine(vec![
            ("GET", "/containers/json", ok(list)),
            ("GET", "/containers/aaaaaaaaaaaa1111/stats", ok(stats)),
        ]);
        let s = Sampler::new(Endpoint::Tcp(addr));
        let j = s.sample();
        assert_eq!(j["available"], true);
        let c = j["containers"].as_array().unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0]["name"], "web");
        assert_eq!(c[0]["health"], "healthy");
        assert_eq!(c[0]["mem"], "100 MB");
        assert_eq!(c[1]["project"], "shop");
        assert!(c[1].get("mem").is_none());
        assert_eq!(s.known.lock().unwrap().len(), 2);
    }

    #[test]
    fn control_and_errors_against_fake_engine() {
        let (addr, rx) = fake_engine(vec![
            ("POST", "/containers/aaaaaaaaaaaa1111/stop", "HTTP/1.1 204 No Content\r\n\r\n".into()),
            ("POST", "/containers/bbbbbbbbbbbb2222/start", "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 28\r\n\r\n{\"message\":\"port in use...\"}".into()),
        ]);
        let d = Docker { endpoint: Endpoint::Tcp(addr) };
        d.control("aaaaaaaaaaaa1111", "stop").unwrap();
        assert_eq!(rx.recv().unwrap(), "POST /containers/aaaaaaaaaaaa1111/stop?t=5 HTTP/1.1");
        let e = d.control("bbbbbbbbbbbb2222", "start").unwrap_err().to_string();
        assert!(e.contains("port in use"), "{e}");
        assert!(d.control("cccccccccccc3333", "start").unwrap_err().to_string().contains("no such container"));
    }

    #[test]
    fn engine_down_is_reported_not_failed() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        drop(l);
        let j = Sampler::new(Endpoint::Tcp(addr)).sample();
        assert_eq!(j["available"], false);
        assert_eq!(j["error"], "Docker is not running");
    }
}
