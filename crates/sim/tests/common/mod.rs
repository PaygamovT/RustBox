#![allow(dead_code)]

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use rustbox_agent::server::{
    start, AgentOptions, FakeStats, ManualClock, RunningAgent, StatsSource,
};
use rustbox_sim::{SimConfig, SimPhone};

/// Fixed ports for restarting an agent where it was.
#[derive(Clone, Copy, Default)]
pub struct Ports {
    pub local: u16,
    pub usb: u16,
    pub lan: u16,
}

pub struct TestAgent {
    pub agent: RunningAgent,
    pub stats: Arc<FakeStats>,
    pub clock: Arc<ManualClock>,
    pub dir: tempfile::TempDir,
}

pub const T0: u64 = 1_700_000_000_000;

pub struct Opts {
    pub lan: bool,
    pub editor: bool,
}

pub async fn start_with(
    dir: &Path,
    ports: Ports,
    opts: Opts,
    stats: Arc<dyn StatsSource>,
    clock: Arc<ManualClock>,
) -> RunningAgent {
    let mut o = AgentOptions::new(dir);
    o.local_port = ports.local;
    o.usb_port = ports.usb;
    o.lan_port = ports.lan;
    o.lan_enabled = opts.lan;
    o.pc_name = Some("SIM-PC".into());
    o.clock = Some(clock);
    if opts.editor {
        o.extra_local_router = Some(rustbox_editor::router());
    }
    start(o, stats).await.expect("agent starts")
}

impl TestAgent {
    pub async fn new(lan: bool) -> TestAgent {
        let dir = tempfile::tempdir().unwrap();
        let stats = Arc::new(FakeStats::new());
        let clock = Arc::new(ManualClock::new(T0));
        let agent = start_with(
            dir.path(),
            Ports::default(),
            Opts { lan, editor: false },
            stats.clone(),
            clock.clone(),
        )
        .await;
        TestAgent {
            agent,
            stats,
            clock,
            dir,
        }
    }

    pub fn ports(&self) -> Ports {
        Ports {
            local: self.agent.local_addr.port(),
            usb: self.agent.usb_addr.port(),
            lan: self.agent.current_lan_addr().map(|a| a.port()).unwrap_or(0),
        }
    }

    /// Local listener (no key needed).
    pub fn local_phone(&self) -> SimPhone {
        SimPhone::usb(self.agent.local_addr)
    }

    pub fn usb_phone(&self) -> SimPhone {
        SimPhone::usb(self.agent.usb_addr)
    }

    pub fn lan_addr(&self) -> SocketAddr {
        let a = self.agent.current_lan_addr().expect("lan listener running");
        SocketAddr::new("127.0.0.1".parse().unwrap(), a.port())
    }

    pub fn wifi_phone(&self) -> SimPhone {
        SimPhone::wifi(self.lan_addr(), &self.agent.fingerprint)
    }
}

/// Timings fast enough for tests but safely above the 1 s stats cadence (stall = 2 s).
pub fn fast() -> SimConfig {
    SimConfig::scaled(0.4)
}

pub fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}
