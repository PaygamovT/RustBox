//! Network helpers of the web-accounts group: URL parsing, the target guard (no cloud metadata or
//! link-local addresses, LAN hosts are fine), bounded HTTP without redirects, base64, secrets.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

use crate::platform::SecretStore;

/// A parsed `http(s)://[user:pass@]host[:port]/path?query` address.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub https: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
    pub userinfo: Option<(String, String)>,
}

impl Target {
    pub fn parse(url: &str) -> Result<Target> {
        let url = url.trim();
        let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
            (true, r)
        } else if let Some(r) = url.strip_prefix("http://") {
            (false, r)
        } else {
            bail!("the address must start with http:// or https://");
        };
        let (auth, path) = match rest.find(['/', '?', '#']) {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        let path = path.split('#').next().unwrap_or("");
        let path = if path.is_empty() {
            "/".to_string()
        } else if path.starts_with('?') {
            format!("/{path}")
        } else {
            path.to_string()
        };
        let (userinfo, hostport) = match auth.rsplit_once('@') {
            Some((u, h)) => {
                let (user, pass) = u.split_once(':').unwrap_or((u, ""));
                (Some((percent_decode(user), percent_decode(pass))), h)
            }
            None => (None, auth),
        };
        let default_port = if https { 443 } else { 80 };
        let (host, port) = if let Some(v6) = hostport.strip_prefix('[') {
            let (h, after) = v6.split_once(']').ok_or_else(|| anyhow!("bad IPv6 address"))?;
            let port = match after.strip_prefix(':') {
                Some(p) => p.parse().map_err(|_| anyhow!("bad port"))?,
                None => default_port,
            };
            (h.to_string(), port)
        } else if let Some((h, p)) = hostport.rsplit_once(':') {
            (h.to_string(), p.parse().map_err(|_| anyhow!("bad port"))?)
        } else {
            (hostport.to_string(), default_port)
        };
        if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
            bail!("the address has no valid host");
        }
        Ok(Target { https, host, port, path, userinfo })
    }

    /// The address without credentials (what may appear in messages).
    pub fn display(&self) -> String {
        format!("{}://{}:{}", if self.https { "https" } else { "http" }, self.host, self.port)
    }

    /// `scheme://host:port/path` without credentials, for the HTTP client.
    pub fn clean_url(&self) -> String {
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        format!("{}://{}:{}{}", if self.https { "https" } else { "http" }, host, self.port, self.path)
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Percent-encode a path segment or query value.
pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Addresses user-supplied URLs must never reach: cloud metadata services, link-local, unspecified
/// and multicast ranges. Loopback and private LAN ranges are allowed (Home Assistant, printers).
pub fn blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => blocked_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(m) = v6.to_ipv4_mapped() {
                return blocked_v4(m);
            }
            let seg = v6.segments();
            v6.is_unspecified()
                || v6.is_multicast()
                || (seg[0] & 0xffc0) == 0xfe80 // fe80::/10 link-local
                || v6 == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254) // AWS IPv6 metadata
        }
    }
}

fn blocked_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.is_link_local() // 169.254.0.0/16 (AWS/GCP/Azure metadata)
        || o[0] == 0
        || ip == Ipv4Addr::new(100, 100, 100, 200) // Alibaba metadata (the rest of 100.64/10 is Tailscale)
}

const BLOCKED_NAMES: [&str; 5] = [
    "metadata",
    "metadata.google.internal",
    "instance-data",
    "instance-data.ec2.internal",
    "metadata.azure.com",
];

/// Check a host (literal or name) before connecting. Resolves names and rejects when any answer
/// is blocked. (A DNS answer that changes between this check and the connect is not covered.)
pub fn check_host(host: &str, port: u16) -> Result<()> {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    if BLOCKED_NAMES.contains(&h.as_str()) {
        bail!("this address is not allowed");
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        if blocked_ip(ip) {
            bail!("this address is not allowed");
        }
        return Ok(());
    }
    let addrs: Vec<_> = (h.as_str(), port)
        .to_socket_addrs()
        .with_context(|| format!("cannot resolve {host}"))?
        .collect();
    if addrs.is_empty() {
        bail!("cannot resolve {host}");
    }
    if addrs.iter().any(|a| blocked_ip(a.ip())) {
        bail!("this address is not allowed");
    }
    Ok(())
}

/// Resolve and check a host, returning the first allowed socket address.
pub fn resolve_checked(host: &str, port: u16) -> Result<std::net::SocketAddr> {
    check_host(host, port)?;
    (host, port)
        .to_socket_addrs()
        .with_context(|| format!("cannot resolve {host}"))?
        .next()
        .ok_or_else(|| anyhow!("cannot resolve {host}"))
}

pub fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

pub fn basic_auth(user: &str, pass: &str) -> String {
    format!("Basic {}", base64(format!("{user}:{pass}").as_bytes()))
}

/// Split a feed param on `|` into exactly `n` parts (the last one keeps any further `|`).
pub fn parts(param: Option<&str>, n: usize) -> Result<Vec<&str>> {
    let p = param.ok_or_else(|| anyhow!("the widget is not set up"))?;
    let v: Vec<&str> = p.splitn(n, '|').collect();
    if v.len() < n {
        bail!("the widget is not set up");
    }
    Ok(v)
}

/// A secret by name; `None` when the name is empty or not stored. The value never goes into errors.
pub fn secret(store: &Arc<dyn SecretStore>, name: &str) -> Option<String> {
    let n = name.trim();
    if n.is_empty() {
        None
    } else {
        store.get(n).filter(|v| !v.is_empty())
    }
}

pub fn require_secret(store: &Arc<dyn SecretStore>, name: &str) -> Result<String> {
    secret(store, name).ok_or_else(|| anyhow!("secret '{}' is not set", name.trim()))
}

/// Bounded blocking HTTP client: no redirects, the target guard on every call, size limits.
#[derive(Clone)]
pub struct Net {
    agent: ureq::Agent,
}

impl Default for Net {
    fn default() -> Self {
        Net::new(Duration::from_secs(8))
    }
}

/// Default body limit for JSON answers.
pub const MAX_JSON: u64 = 4 * 1024 * 1024;

impl Net {
    #[allow(deprecated)]
    pub fn new(timeout: Duration) -> Net {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .build();
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .tls_config(tls)
            .max_redirects(0)
            .http_status_as_error(false)
            .user_agent("rustbox-agent")
            .build()
            .new_agent();
        Net { agent }
    }

    fn prepare(&self, url: &str) -> Result<(String, Option<String>)> {
        let t = Target::parse(url)?;
        check_host(&t.host, t.port)?;
        let auth = t.userinfo.as_ref().map(|(u, p)| basic_auth(u, p));
        Ok((t.clean_url(), auth))
    }

    fn finish(resp: ureq::http::Response<ureq::Body>, max: u64) -> Result<Vec<u8>> {
        let status = resp.status().as_u16();
        if (300..400).contains(&status) {
            bail!("the server answered with a redirect (not followed)");
        }
        if status >= 400 {
            bail!("HTTP {status}");
        }
        let mut resp = resp;
        resp.body_mut()
            .with_config()
            .limit(max)
            .read_to_vec()
            .context("cannot read the answer (too large?)")
    }

    pub fn get(&self, url: &str, headers: &[(&str, &str)], max: u64) -> Result<Vec<u8>> {
        let (clean, auth) = self.prepare(url)?;
        let mut req = self.agent.get(&clean);
        if let Some(a) = &auth {
            req = req.header("Authorization", a.as_str());
        }
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = req.call().map_err(|e| http_error("GET", &e))?;
        Self::finish(resp, max)
    }

    pub fn get_json(&self, url: &str, headers: &[(&str, &str)]) -> Result<Value> {
        let b = self.get(url, headers, MAX_JSON)?;
        serde_json::from_slice(&b).context("the answer is not JSON")
    }

    pub fn post_json(&self, url: &str, body: &Value, headers: &[(&str, &str)]) -> Result<Value> {
        let (clean, auth) = self.prepare(url)?;
        let mut req = self.agent.post(&clean);
        if let Some(a) = &auth {
            req = req.header("Authorization", a.as_str());
        }
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = req.send_json(body).map_err(|e| http_error("POST", &e))?;
        let b = Self::finish(resp, MAX_JSON)?;
        if b.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&b).context("the answer is not JSON")
    }

    /// HTTP status of a GET (any status is an answer; errors only when nothing answers).
    pub fn status(&self, url: &str, headers: &[(&str, &str)]) -> Result<u16> {
        let (clean, auth) = self.prepare(url)?;
        let mut req = self.agent.get(&clean);
        if let Some(a) = &auth {
            req = req.header("Authorization", a.as_str());
        }
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = req.call().map_err(|e| http_error("GET", &e))?;
        Ok(resp.status().as_u16())
    }

    /// Open a GET stream (for MJPEG) after the guard; the caller reads a bounded amount.
    pub fn open(&self, url: &str, headers: &[(&str, &str)]) -> Result<ureq::http::Response<ureq::Body>> {
        let (clean, auth) = self.prepare(url)?;
        let mut req = self.agent.get(&clean);
        if let Some(a) = &auth {
            req = req.header("Authorization", a.as_str());
        }
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = req.call().map_err(|e| http_error("GET", &e))?;
        let status = resp.status().as_u16();
        if (300..400).contains(&status) {
            bail!("the server answered with a redirect (not followed)");
        }
        if status >= 400 {
            bail!("HTTP {status}");
        }
        Ok(resp)
    }
}

/// An error text without the URL (it may carry a token).
fn http_error(method: &str, e: &ureq::Error) -> anyhow::Error {
    match e {
        ureq::Error::StatusCode(c) => anyhow!("{method} failed: HTTP {c}"),
        ureq::Error::Timeout(_) => anyhow!("{method} failed: timeout"),
        _ => anyhow!("{method} failed: connection error"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_addresses() {
        let t = Target::parse("http://user:p%40ss@192.168.1.5:8123/path?a=1").unwrap();
        assert_eq!((t.host.as_str(), t.port, t.path.as_str()), ("192.168.1.5", 8123, "/path?a=1"));
        assert_eq!(t.userinfo, Some(("user".into(), "p@ss".into())));
        assert_eq!(t.clean_url(), "http://192.168.1.5:8123/path?a=1");
        let t = Target::parse("https://[fe80::1]/x").unwrap();
        assert_eq!((t.host.as_str(), t.port, t.https), ("fe80::1", 443, true));
        assert_eq!(Target::parse("http://host").unwrap().path, "/");
        assert!(Target::parse("ftp://host").is_err());
        assert!(Target::parse("http://").is_err());
        assert!(Target::parse("http://h:99999/").is_err());
    }

    #[test]
    fn metadata_and_link_local_are_blocked_but_lan_is_not() {
        for h in ["169.254.169.254", "fe80::1", "::ffff:169.254.169.254", "0.0.0.0", "224.0.0.1", "100.100.100.200", "metadata.google.internal", "METADATA.google.internal.", "fd00:ec2::254"] {
            assert!(check_host(h, 80).is_err(), "{h}");
        }
        for h in ["127.0.0.1", "::1", "192.168.1.20", "10.0.0.7", "172.16.0.1", "100.64.0.1", "localhost"] {
            assert!(check_host(h, 80).is_ok(), "{h}");
        }
    }

    #[test]
    fn guard_stops_requests_before_connecting() {
        let n = Net::default();
        assert!(n.get_json("http://169.254.169.254/latest/meta-data/", &[]).unwrap_err().to_string().contains("not allowed"));
        assert!(n.get("http://[fe80::1]/", &[], 10).is_err());
    }

    #[test]
    fn base64_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(basic_auth("a", "b"), "Basic YTpi");
    }

    #[test]
    fn param_split_keeps_the_tail() {
        assert_eq!(parts(Some("a|b|c|d"), 3).unwrap(), vec!["a", "b", "c|d"]);
        assert!(parts(Some("a|b"), 3).is_err());
        assert!(parts(None, 1).is_err());
    }
}
