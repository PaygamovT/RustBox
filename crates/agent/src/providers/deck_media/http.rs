//! Bounded blocking HTTP for the deck-media providers: no redirects (tokens must not travel on), the
//! target guard of the web-accounts group on every call, size limits, and error texts that never
//! contain the URL (it may carry a token).

use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

use crate::providers::web_accounts::net::{check_host, Target};

pub const MAX_BODY: u64 = 4 * 1024 * 1024;

/// Request body.
pub enum Body<'a> {
    None,
    Json(&'a Value),
    /// Pre-encoded `application/x-www-form-urlencoded`.
    Form(&'a str),
}

pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Reply {
    /// Error for any non-2xx answer; `what` names the service in the message.
    pub fn ok(self, what: &str) -> Result<Reply> {
        match self.status {
            200..=299 => Ok(self),
            401 | 403 => bail!("{what} rejected the credentials (HTTP {})", self.status),
            429 => bail!("{what} is rate limiting requests, try again in a moment"),
            s => bail!("{what} answered HTTP {s}"),
        }
    }

    pub fn json(&self) -> Result<Value> {
        if self.body.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&self.body).context("the answer is not JSON")
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

#[derive(Clone)]
pub struct Http {
    agent: ureq::Agent,
}

impl Default for Http {
    fn default() -> Self {
        Http::new(Duration::from_secs(6))
    }
}

impl Http {
    #[allow(deprecated)]
    pub fn new(timeout: Duration) -> Http {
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
        Http { agent }
    }

    /// One request. `bearer` becomes an `Authorization: Bearer` header; `headers` are added as given.
    pub fn send(&self, method: &str, url: &str, bearer: Option<&str>, headers: &[(&str, &str)], body: Body) -> Result<Reply> {
        let t = Target::parse(url)?;
        check_host(&t.host, t.port)?;
        let url = if t.userinfo.is_some() { t.clean_url() } else { url.trim().to_string() };
        let auth = bearer.map(|b| format!("Bearer {b}"));
        macro_rules! decorate {
            ($req:expr) => {{
                let mut r = $req;
                if let Some(a) = &auth {
                    r = r.header("Authorization", a.as_str());
                }
                for (k, v) in headers {
                    r = r.header(*k, *v);
                }
                r
            }};
        }
        let resp = match method {
            "GET" => decorate!(self.agent.get(&url)).call(),
            "DELETE" => decorate!(self.agent.delete(&url)).call(),
            "PUT" | "POST" => {
                let req = if method == "PUT" { self.agent.put(&url) } else { self.agent.post(&url) };
                let req = decorate!(req);
                match body {
                    Body::None => req.send_empty(),
                    Body::Json(v) => req.send_json(v),
                    Body::Form(f) => req.header("Content-Type", "application/x-www-form-urlencoded").send(f),
                }
            }
            m => bail!("method {m} is not supported"),
        }
        .map_err(|e| match e {
            ureq::Error::Timeout(_) => anyhow!("{method} failed: timeout"),
            _ => anyhow!("{method} failed: connection error"),
        })?;
        let status = resp.status().as_u16();
        let mut resp = resp;
        let body = resp
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_to_vec()
            .unwrap_or_default();
        Ok(Reply { status, body })
    }

    pub fn get(&self, url: &str, bearer: Option<&str>, headers: &[(&str, &str)]) -> Result<Reply> {
        self.send("GET", url, bearer, headers, Body::None)
    }
}

/// Percent-encode a query value.
pub fn enc(s: &str) -> String {
    crate::providers::web_accounts::net::url_encode(s)
}

/// A secret by name (never in errors).
pub fn secret(store: &Arc<dyn crate::platform::SecretStore>, name: &str) -> Result<String> {
    crate::providers::web_accounts::net::require_secret(store, name)
}
