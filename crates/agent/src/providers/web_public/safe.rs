//! HTTP client for addresses the user typed (websites, feeds, image, html, ntfy).
//!
//! Private-network and loopback hosts are allowed (checking a NAS or router is the point of
//! `websites`), but link-local, unspecified, multicast and cloud-metadata addresses are refused:
//! the filter sits in the DNS resolver, so it also covers redirects and DNS rebinding. Responses
//! are cut at a size limit, requests have a time limit, redirects are capped and only `http(s)`
//! URLs without embedded credentials are accepted.

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

/// Is this address one a user-typed URL must never reach?
pub fn blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => blocked_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return blocked_v4(v4);
            }
            let seg = v6.segments();
            v6.is_unspecified()
                || v6.is_multicast()
                || (seg[0] & 0xffc0) == 0xfe80 // fe80::/10 link-local
                || v6 == Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254) // AWS IPv6 metadata
        }
    }
}

fn blocked_v4(ip: Ipv4Addr) -> bool {
    ip.is_unspecified()
        || ip.is_link_local() // 169.254.0.0/16, includes 169.254.169.254
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip == Ipv4Addr::new(100, 100, 100, 200) // Alibaba metadata
}

/// Cheap pre-check of a user URL; the resolver enforces the address rules.
pub fn check_url(url: &str) -> Result<Uri> {
    let url = url.trim();
    if url.len() > 2000 {
        bail!("address is too long");
    }
    let uri: Uri = url.parse().map_err(|_| anyhow!("not a valid address"))?;
    match uri.scheme_str() {
        Some("http") | Some("https") => {}
        _ => bail!("only http:// and https:// addresses are allowed"),
    }
    let Some(auth) = uri.authority() else {
        bail!("address has no host");
    };
    if auth.as_str().contains('@') {
        bail!("addresses with a user name or password are not allowed");
    }
    let host = auth.host().to_ascii_lowercase();
    if host.is_empty() || host == "metadata.google.internal" || host == "metadata" {
        bail!("this host is not allowed");
    }
    Ok(uri)
}

#[derive(Debug)]
struct SafeResolver(DefaultResolver);

impl Resolver for SafeResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let all = self.0.resolve(uri, config, timeout)?;
        let mut out = self.empty();
        for a in all.iter().filter(|a| !blocked_ip(a.ip())) {
            out.push(*a);
        }
        if out.is_empty() {
            return Err(ureq::Error::BadUri(
                "this address is not allowed (link-local or metadata range)".into(),
            ));
        }
        Ok(out)
    }
}

/// One fetched response (status is never turned into an error; the caller decides).
pub struct Fetched {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    /// The body was longer than the limit and was cut.
    pub truncated: bool,
}

impl Fetched {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

#[derive(Clone)]
pub struct SafeHttp {
    agent: ureq::Agent,
}

impl SafeHttp {
    #[allow(deprecated)] // ring provider without post-quantum groups is all we need
    pub fn new(timeout: Duration) -> SafeHttp {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .build();
        let config = Config::builder()
            .timeout_global(Some(timeout))
            .tls_config(tls)
            .http_status_as_error(false)
            .max_redirects(4)
            .user_agent("Mozilla/5.0 (compatible; rustbox-agent)")
            .build();
        let agent =
            ureq::Agent::with_parts(config, DefaultConnector::default(), SafeResolver(DefaultResolver::default()));
        SafeHttp { agent }
    }

    /// GET `url`, reading at most `max` bytes of the body.
    pub fn get(&self, url: &str, headers: &[(&str, &str)], max: u64) -> Result<Fetched> {
        check_url(url)?;
        let mut req = self.agent.get(url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut resp = req.call().map_err(|e| anyhow!("request failed: {e}"))?;
        let status = resp.status().as_u16();
        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let mut body = Vec::new();
        resp.body_mut()
            .as_reader()
            .take(max + 1)
            .read_to_end(&mut body)
            .context("cannot read the answer")?;
        let truncated = body.len() as u64 > max;
        body.truncate(max as usize);
        Ok(Fetched { status, content_type, body, truncated })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_rules() {
        let b = |s: &str| blocked_ip(s.parse().unwrap());
        assert!(b("169.254.169.254") && b("169.254.1.1") && b("0.0.0.0") && b("224.0.0.1"));
        assert!(b("fe80::1") && b("::") && b("::ffff:169.254.169.254") && b("fd00:ec2::254"));
        assert!(b("100.100.100.200"));
        assert!(!b("127.0.0.1") && !b("192.168.1.10") && !b("10.0.0.2") && !b("8.8.8.8") && !b("::1"));
    }

    #[test]
    fn url_rules() {
        assert!(check_url("https://example.com/a?b=1").is_ok());
        assert!(check_url("http://192.168.1.2:8080/").is_ok());
        assert!(check_url("file:///etc/passwd").is_err());
        assert!(check_url("ftp://example.com").is_err());
        assert!(check_url("http://user:pw@example.com/").is_err());
        assert!(check_url("http://metadata.google.internal/x").is_err());
        assert!(check_url("nonsense").is_err());
    }

    #[test]
    fn metadata_address_is_refused_by_the_client() {
        let c = SafeHttp::new(Duration::from_secs(3));
        let e = c.get("http://169.254.169.254/latest/meta-data/", &[], 1000).err().unwrap();
        assert!(!e.to_string().is_empty());
    }
}
