//! The agent's HTTP server: three listeners (local, USB, LAN), SSE hub, pairing and persistence.

mod clock;
mod devices;
mod hub;
mod listen;
pub mod mcp_http;
mod phone_app;
mod places_route;
mod plugin_routes;
mod routes;
mod tasks_routes;
mod voice_route;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use anyhow::{Context, Result};
use rustbox_protocol::{State, DEFAULT_LAN_PORT, DEFAULT_LOCAL_PORT, DEFAULT_USB_PORT};
use tokio::net::TcpListener;

pub use clock::{Clock, ManualClock, SystemClock};
pub use routes::Kind;

use hub::{Hub, HubInit};

/// Produces PC statistics. Implemented by the stats module; called from a blocking thread at
/// most once per second while an SSE client is attached (and on demand for `GET /api/state`).
/// The server assigns `State::ev` itself and fills `t` if the source leaves it 0.
pub trait StatsSource: Send + Sync {
    fn sample(&self) -> State;
}

/// Deterministic source for tests; counts how often it was sampled.
#[derive(Default)]
pub struct FakeStats {
    calls: AtomicUsize,
}

impl FakeStats {
    pub fn new() -> Self {
        Self::default()
    }

    /// How many times `sample` was called.
    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl StatsSource for FakeStats {
    fn sample(&self) -> State {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) as f64 + 1.0;
        let mut s = State::default();
        s.cpu.total = n;
        s.ram.percent = 50.0;
        s.uptime_s = 1;
        s
    }
}

/// Loopback port of MCP over HTTP.
pub const DEFAULT_MCP_PORT: u16 = 8768;

/// Everything `start` needs. Port 0 means "pick an ephemeral port".
pub struct AgentOptions {
    pub data_dir: PathBuf,
    pub local_port: u16,
    pub usb_port: u16,
    pub lan_port: u16,
    /// Loopback port of the MCP-over-HTTP listener (only started once a key exists).
    pub mcp_port: u16,
    /// Force the LAN listener on even if `config.lan.enabled` is false. The listener also
    /// follows `config.lan.enabled` at runtime (PUT /api/config starts/stops it).
    pub lan_enabled: bool,
    /// Address of the Local and USB listeners (loopback in production).
    pub bind_local: IpAddr,
    /// Address of the LAN listener.
    pub bind_lan: IpAddr,
    /// PC name shown to phones; defaults to the host name.
    pub pc_name: Option<String>,
    /// Clock override (tests).
    pub clock: Option<Arc<dyn Clock>>,
    /// Mounted on the Local listener as fallback (the editor UI serves `/` from here).
    pub extra_local_router: Option<axum::Router>,
    /// Provider/action registry override (tests). Default: `providers::register_all`.
    pub registry: Option<crate::platform::Registry>,
    /// Feed scheduling override (tests). Default: 1 s minimum interval, 10 s timeout.
    pub feed_options: Option<crate::platform::FeedHubOptions>,
    /// Folder with the phone app to hand out. Default: `phone` next to the program.
    pub phone_dir: Option<PathBuf>,
}

impl AgentOptions {
    /// Defaults from `docs/PROTOCOL.md`: 8765/8767/8766, LAN off, loopback only.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        AgentOptions {
            data_dir: data_dir.into(),
            local_port: DEFAULT_LOCAL_PORT,
            usb_port: DEFAULT_USB_PORT,
            lan_port: DEFAULT_LAN_PORT,
            mcp_port: DEFAULT_MCP_PORT,
            lan_enabled: false,
            bind_local: IpAddr::V4(Ipv4Addr::LOCALHOST),
            bind_lan: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            pc_name: None,
            clock: None,
            extra_local_router: None,
            registry: None,
            feed_options: None,
            phone_dir: None,
        }
    }
}

/// A running agent. Dropping it does not stop the listeners; call [`RunningAgent::shutdown`].
pub struct RunningAgent {
    pub local_addr: SocketAddr,
    pub usb_addr: SocketAddr,
    pub mcp_addr: Option<SocketAddr>,
    /// LAN address if the listener was running at start; see [`RunningAgent::current_lan_addr`].
    pub lan_addr: Option<SocketAddr>,
    /// SHA-256 hex of the LAN certificate.
    pub fingerprint: String,
    hub: Arc<Hub>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl RunningAgent {
    /// LAN listener address right now (it can be started/stopped by config changes).
    pub fn current_lan_addr(&self) -> Option<SocketAddr> {
        self.hub.lan_addr()
    }

    /// Current config.
    pub fn config(&self) -> rustbox_protocol::Config {
        self.hub.config()
    }

    /// Ask connected phones to switch to `page` (SSE `page` event).
    pub fn send_page(&self, page: &str) {
        self.hub.send_page(page);
    }

    /// Number of attached SSE clients.
    pub fn sse_clients(&self) -> usize {
        self.hub.client_count()
    }

    /// Stop all listeners and the sampler, dropping open connections.
    pub async fn shutdown(self) {
        self.hub.cancel.cancel();
        let _ = self.hub.set_lan(false).await;
        for t in self.tasks {
            let _ = t.await;
        }
    }
}

fn default_pc_name() -> String {
    for var in ["COMPUTERNAME", "HOSTNAME"] {
        if let Ok(v) = std::env::var(var) {
            if !v.trim().is_empty() {
                return v.trim().to_string();
            }
        }
    }
    if let Ok(v) = std::fs::read_to_string("/etc/hostname") {
        if !v.trim().is_empty() {
            return v.trim().to_string();
        }
    }
    "rustbox-pc".to_string()
}

/// Bind the listeners and start serving.
pub async fn start(opts: AgentOptions, stats: Arc<dyn StatsSource>) -> Result<RunningAgent> {
    let store = crate::store::Store::open(&opts.data_dir)
        .with_context(|| format!("open data dir {}", opts.data_dir.display()))?;
    let pc = opts.pc_name.clone().unwrap_or_else(default_pc_name);
    let identity = crate::tls::TlsIdentity::load_or_create(&opts.data_dir, &pc)?;
    let fingerprint = identity.fingerprint.clone();
    let config = store.load_config();
    let local = TcpListener::bind((opts.bind_local, opts.local_port))
        .await
        .with_context(|| format!("bind local listener on port {}", opts.local_port))?;
    let usb = TcpListener::bind((opts.bind_local, opts.usb_port))
        .await
        .with_context(|| format!("bind USB listener on port {}", opts.usb_port))?;
    let (local_addr, usb_addr) = (local.local_addr()?, usb.local_addr()?);

    // token + port for `rustbox-hook` (docs/HOOKS.md)
    if let Err(e) = crate::providers::hooks::write_hook_info(&opts.data_dir, local_addr.port()) {
        eprintln!("warning: cannot write hook.json: {e}");
    }
    let registry = opts.registry.unwrap_or_else(|| {
        let mut r = crate::platform::Registry::new();
        crate::providers::register_all(&mut r);
        r
    });
    let widget_data = Arc::new(
        crate::platform::WidgetDataStore::open(&opts.data_dir).context("open widget-data dir")?,
    );
    let secrets = Arc::new(crate::platform::FileSecretStore::open(&opts.data_dir));
    let hub = Hub::new(HubInit {
        registry: Arc::new(registry),
        secrets,
        widget_data,
        feed_opts: opts.feed_options.unwrap_or_default(),
        stats,
        store,
        clock: opts.clock.unwrap_or_else(|| Arc::new(SystemClock)),
        identity,
        pc,
        usb_port: usb_addr.port(),
        lan_port: opts.lan_port,
        bind_lan: opts.bind_lan,
        phone_dir: opts.phone_dir,
        lan_forced: opts.lan_enabled,
        config,
    });

    let mut tasks = vec![
        tokio::spawn(listen::serve(
            local,
            routes::router_with(hub.clone(), Kind::Local, opts.extra_local_router),
            None,
            hub.cancel.child_token(),
        )),
        tokio::spawn(listen::serve(
            usb,
            routes::router(hub.clone(), Kind::Usb),
            None,
            hub.cancel.child_token(),
        )),
        tokio::spawn(hub.clone().run_sampler()),
    ];
    let mut mcp_addr = None;
    if let Some(key) = mcp_http::key(&opts.data_dir) {
        // a taken port must not stop the panel
        match TcpListener::bind((opts.bind_local, opts.mcp_port)).await {
            Ok(l) => {
                mcp_addr = l.local_addr().ok();
                tasks.push(tokio::spawn(listen::serve(
                    l,
                    mcp_http::router(hub.clone(), key),
                    None,
                    hub.cancel.child_token(),
                )));
            }
            Err(e) => eprintln!("warning: no MCP over HTTP on port {}: {e}", opts.mcp_port),
        }
    }
    if hub.lan_effective() {
        hub.set_lan(true).await.context("start LAN listener")?;
    }
    Ok(RunningAgent {
        local_addr,
        usb_addr,
        mcp_addr,
        lan_addr: hub.lan_addr(),
        fingerprint,
        hub,
        tasks,
    })
}

impl StatsSource for crate::stats::SystemStats {
    fn sample(&self) -> State {
        crate::stats::SystemStats::sample(self)
    }
}
