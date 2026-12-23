//! Tiny blocking HTTP client for providers (rustls with the ring backend only).

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::Value;

/// Blocking GET/POST helper with a timeout. Call it only from `Provider::sample` /
/// `ActionHandler::handle` (they run on blocking threads).
#[derive(Clone)]
pub struct HttpClient {
    agent: ureq::Agent,
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new(Duration::from_secs(8))
    }
}

impl HttpClient {
    /// `timeout` bounds the whole request (keep it below the 10 s sample timeout).
    #[allow(deprecated)] // ring provider without post-quantum groups is all we need
    pub fn new(timeout: Duration) -> HttpClient {
        Self::with_redirects(timeout, 10)
    }

    /// Like [`HttpClient::new`] but never follows a redirect, for requests that carry a token to
    /// a server the user named (the token must not travel on to another host).
    pub fn without_redirects(timeout: Duration) -> HttpClient {
        Self::with_redirects(timeout, 0)
    }

    #[allow(deprecated)]
    fn with_redirects(timeout: Duration, max_redirects: u32) -> HttpClient {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .build();
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .max_redirects(max_redirects)
            .tls_config(tls)
            .user_agent("rustbox-agent")
            .build()
            .new_agent();
        HttpClient { agent }
    }

    /// GET and parse a JSON body. `headers` are `(name, value)` pairs.
    pub fn get_json(&self, url: &str, headers: &[(&str, &str)]) -> Result<Value> {
        let mut req = self.agent.get(url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut resp = req.call().map_err(|e| anyhow::anyhow!("GET failed: {e}"))?;
        resp.body_mut()
            .read_json::<Value>()
            .context("response is not JSON")
    }

    /// GET that reports the HTTP status instead of failing on it:
    /// `(status, Retry-After in seconds, JSON body or null)`.
    pub fn get_json_status(
        &self,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Option<u64>, Value)> {
        let mut req = self
            .agent
            .get(url)
            .config()
            .http_status_as_error(false)
            .build();
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut resp = req.call().map_err(|e| anyhow::anyhow!("GET failed: {e}"))?;
        let wait = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok()?.trim().parse().ok());
        let status = resp.status().as_u16();
        let body = resp.body_mut().read_json::<Value>();
        Ok((
            status,
            wait,
            if status == 200 {
                body.context("response is not JSON")?
            } else {
                Value::Null
            },
        ))
    }

    /// GET a text body.
    pub fn get_text(&self, url: &str, headers: &[(&str, &str)]) -> Result<String> {
        let mut req = self.agent.get(url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut resp = req.call().map_err(|e| anyhow::anyhow!("GET failed: {e}"))?;
        resp.body_mut().read_to_string().context("cannot read body")
    }

    /// GET a binary body of at most `max` bytes (errors when it is larger).
    pub fn get_bytes(&self, url: &str, headers: &[(&str, &str)], max: u64) -> Result<Vec<u8>> {
        let mut req = self.agent.get(url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut resp = req.call().map_err(|e| anyhow::anyhow!("GET failed: {e}"))?;
        resp.body_mut()
            .with_config()
            .limit(max)
            .read_to_vec()
            .context("cannot read body")
    }

    /// POST `application/x-www-form-urlencoded` fields and parse a JSON response (OAuth token calls).
    pub fn post_form(&self, url: &str, fields: &[(&str, &str)]) -> Result<Value> {
        let enc = |s: &str| -> String {
            s.bytes()
                .map(|b| {
                    if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                        (b as char).to_string()
                    } else {
                        format!("%{b:02X}")
                    }
                })
                .collect()
        };
        let body = fields
            .iter()
            .map(|(k, v)| format!("{}={}", enc(k), enc(v)))
            .collect::<Vec<_>>()
            .join("&");
        let mut resp = self
            .agent
            .post(url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .send(body.as_str())
            .map_err(|e| anyhow::anyhow!("POST failed: {e}"))?;
        resp.body_mut()
            .read_json::<Value>()
            .context("response is not JSON")
    }

    /// POST a JSON body and parse a JSON response.
    pub fn post_json(&self, url: &str, body: &Value, headers: &[(&str, &str)]) -> Result<Value> {
        let mut req = self.agent.post(url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut resp = req
            .send_json(body)
            .map_err(|e| anyhow::anyhow!("POST failed: {e}"))?;
        resp.body_mut()
            .read_json::<Value>()
            .context("response is not JSON")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn serve_once(reply: &'static str) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            // Drain the rest of a request body before replying, or the client sees a reset.
            let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
            while s.read(&mut buf).is_ok_and(|n| n > 0) {}
            let _ = s.write_all(reply.as_bytes());
        });
        format!("http://{addr}/")
    }

    #[test]
    fn get_and_post_json_against_local_server() {
        let c = HttpClient::default();
        let url = serve_once(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 8\r\nConnection: close\r\n\r\n{\"a\": 1}",
        );
        assert_eq!(c.get_json(&url, &[]).unwrap()["a"], 1);
        let url = serve_once(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 6\r\nConnection: close\r\n\r\n[1, 2]",
        );
        assert_eq!(
            c.post_json(&url, &serde_json::json!({"x": 1}), &[])
                .unwrap()[1],
            2
        );
    }

    #[test]
    fn errors_are_reported() {
        let c = HttpClient::new(Duration::from_secs(2));
        let url = serve_once("HTTP/1.1 500 Oops\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        assert!(c.get_json(&url, &[]).is_err());
        assert!(c.get_json("http://127.0.0.1:1/", &[]).is_err());
    }
}
