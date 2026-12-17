#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use rustbox_agent::server::{start, AgentOptions, FakeStats, ManualClock, RunningAgent};

pub struct Harness {
    pub agent: RunningAgent,
    pub stats: Arc<FakeStats>,
    pub clock: Arc<ManualClock>,
    pub dir: tempfile::TempDir,
    pub http: reqwest::Client,
}

impl Harness {
    pub async fn new(lan: bool) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let stats = Arc::new(FakeStats::new());
        let clock = Arc::new(ManualClock::new(1_700_000_000_000));
        let mut o = AgentOptions::new(dir.path());
        o.local_port = 0;
        o.usb_port = 0;
        o.lan_port = 0;
        o.lan_enabled = lan;
        o.pc_name = Some("TEST-PC".into());
        o.clock = Some(clock.clone());
        let agent = start(o, stats.clone()).await.unwrap();
        Harness {
            agent,
            stats,
            clock,
            dir,
            http: reqwest::Client::new(),
        }
    }

    pub fn local(&self, path: &str) -> String {
        format!("http://{}{}", self.agent.local_addr, path)
    }

    pub fn usb(&self, path: &str) -> String {
        format!("http://{}{}", self.agent.usb_addr, path)
    }

    /// HTTPS client that trusts exactly the agent's certificate (pinned by fingerprint).
    pub fn pinned_client(&self) -> reqwest::Client {
        let pem = std::fs::read(self.dir.path().join("cert.pem")).unwrap();
        let cert = reqwest::Certificate::from_pem(&pem).unwrap();
        reqwest::Client::builder()
            .tls_built_in_root_certs(false)
            .add_root_certificate(cert)
            .build()
            .unwrap()
    }

    pub fn lan(&self, path: &str) -> String {
        let a = self.agent.current_lan_addr().expect("lan listener");
        format!("https://127.0.0.1:{}{}", a.port(), path)
    }

    /// Mint a key through the USB handshake.
    pub async fn usb_key(&self) -> String {
        let d: rustbox_protocol::PairData = self
            .http
            .get(self.usb("/api/pair"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        d.key
    }
}

pub async fn sleep_ms(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}
