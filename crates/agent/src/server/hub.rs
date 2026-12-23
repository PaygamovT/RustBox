//! Shared agent state: config, sampler, SSE broadcast, LAN listener lifecycle.

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU16, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use rustbox_protocol::{Config, Info, PageEvent, SseEvent, State};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, Notify};
use tokio_util::sync::CancellationToken;

use super::routes::{router, Kind};
use super::{listen, Clock, StatsSource};
use crate::pairing::PairingManager;
use crate::platform::{
    FeedHub, FeedHubOptions, HttpClient, ProviderCtx, RateLimiter, Registry, SecretStore,
    WidgetDataStore,
};
use crate::store::Store;
use crate::tls::TlsIdentity;

/// A cached sample older than this is refreshed by `GET /api/state`.
const STALE_AFTER: Duration = Duration::from_millis(1500);

struct LanHandle {
    cancel: CancellationToken,
    task: tokio::task::JoinHandle<()>,
}

pub struct Hub {
    pub stats: Arc<dyn StatsSource>,
    pub store: Store,
    pub clock: Arc<dyn Clock>,
    pub pairing: PairingManager,
    pub identity: TlsIdentity,
    pub pc: String,
    pub usb_port: u16,
    pub lan_port: AtomicU16,
    pub bind_lan: IpAddr,
    /// `AgentOptions::lan_enabled`: forces the LAN listener on regardless of `config.lan.enabled`.
    pub phone_app: super::phone_app::PhoneAppFiles,
    pub lan_forced: bool,
    /// Widget platform (protocol v2).
    pub registry: Arc<Registry>,
    pub ctx: Arc<ProviderCtx>,
    pub feeds: Arc<FeedHub>,
    pub action_limiter: RateLimiter,
    config: RwLock<Config>,
    tx: broadcast::Sender<SseEvent>,
    clients: AtomicUsize,
    wake: Notify,
    ev: AtomicU64,
    latest: Mutex<Option<(State, Instant)>>,
    sample_lock: tokio::sync::Mutex<()>,
    lan: tokio::sync::Mutex<Option<LanHandle>>,
    lan_addr: Mutex<Option<SocketAddr>>,
    pub cancel: CancellationToken,
}

/// Counts an attached SSE client; the sampler only runs while at least one exists.
pub struct ClientGuard(Arc<Hub>);

impl Drop for ClientGuard {
    fn drop(&mut self) {
        if self.0.clients.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.0.feeds.set_demand(false);
        }
    }
}

pub struct HubInit {
    pub stats: Arc<dyn StatsSource>,
    pub store: Store,
    pub clock: Arc<dyn Clock>,
    pub identity: TlsIdentity,
    pub pc: String,
    pub usb_port: u16,
    pub lan_port: u16,
    pub bind_lan: IpAddr,
    pub lan_forced: bool,
    pub config: Config,
    pub registry: Arc<Registry>,
    pub secrets: Arc<dyn SecretStore>,
    pub widget_data: Arc<WidgetDataStore>,
    pub feed_opts: FeedHubOptions,
    pub phone_dir: Option<std::path::PathBuf>,
}

impl Hub {
    pub fn new(i: HubInit) -> Arc<Hub> {
        let (tx, _) = broadcast::channel(256);
        let cancel = CancellationToken::new();
        let ctx = Arc::new(ProviderCtx {
            secrets: i.secrets,
            data_dir: i.store.dir().to_path_buf(),
            widget_data: i.widget_data,
            http: HttpClient::default(),
            clock: i.clock.clone(),
        });
        let sink_tx = tx.clone();
        let feeds = FeedHub::new(
            i.registry.clone(),
            ctx.clone(),
            Arc::new(move |e| {
                let _ = sink_tx.send(SseEvent::Feed(e));
            }),
            i.feed_opts,
            cancel.child_token(),
        );
        feeds.enable_globals();
        feeds.set_config(&i.config);
        ctx.widget_data.retain_config(&i.config);
        Arc::new(Hub {
            registry: i.registry,
            ctx,
            feeds,
            action_limiter: RateLimiter::new(20),
            pairing: PairingManager::new(i.clock.clone()),
            stats: i.stats,
            store: i.store,
            clock: i.clock,
            identity: i.identity,
            pc: i.pc,
            usb_port: i.usb_port,
            lan_port: AtomicU16::new(i.lan_port),
            bind_lan: i.bind_lan,
            phone_app: super::phone_app::PhoneAppFiles::new(i.phone_dir),
            lan_forced: i.lan_forced,
            config: RwLock::new(i.config),
            tx,
            clients: AtomicUsize::new(0),
            wake: Notify::new(),
            ev: AtomicU64::new(0),
            latest: Mutex::new(None),
            sample_lock: tokio::sync::Mutex::new(()),
            lan: tokio::sync::Mutex::new(None),
            lan_addr: Mutex::new(None),
            cancel,
        })
    }

    pub fn config(&self) -> Config {
        self.config.read().unwrap().clone()
    }

    pub fn info(&self) -> Info {
        Info {
            protocol: rustbox_protocol::PROTOCOL_VERSION,
            version: env!("CARGO_PKG_VERSION").to_string(),
            os: std::env::consts::OS.to_string(),
            pc: self.pc.clone(),
            config_rev: self.config.read().unwrap().config_rev,
            usb_port: self.usb_port,
            lan_port: self.lan_port.load(Ordering::SeqCst),
            update: crate::update::status(),
            phone_app: self.phone_app.current(),
        }
    }

    pub fn lan_effective(&self) -> bool {
        self.lan_forced || self.config.read().unwrap().lan.enabled
    }

    pub fn lan_addr(&self) -> Option<SocketAddr> {
        *self.lan_addr.lock().unwrap()
    }

    pub fn client_count(&self) -> usize {
        self.clients.load(Ordering::SeqCst)
    }

    /// Register an SSE client and wake the sampler.
    pub fn attach_client(self: &Arc<Self>) -> ClientGuard {
        if self.clients.fetch_add(1, Ordering::SeqCst) == 0 {
            self.feeds.set_demand(true);
        }
        self.wake.notify_one();
        ClientGuard(self.clone())
    }

    pub fn subscribe(&self) -> broadcast::Receiver<SseEvent> {
        self.tx.subscribe()
    }

    pub fn publish(&self, e: SseEvent) {
        // No receivers is fine.
        let _ = self.tx.send(e);
    }

    pub fn send_page(&self, page: &str) {
        self.publish(SseEvent::Page(PageEvent { page: page.into() }));
    }

    /// The most recent sample if it is fresh enough to reuse.
    pub fn fresh_latest(&self) -> Option<State> {
        let g = self.latest.lock().unwrap();
        g.as_ref()
            .filter(|(_, at)| at.elapsed() < STALE_AFTER)
            .map(|(s, _)| s.clone())
    }

    /// Take a new sample now. The server owns `ev` (monotonic) and fills `t` if the source left it 0.
    async fn refresh(&self) -> State {
        let _g = self.sample_lock.lock().await;
        let stats = self.stats.clone();
        let mut s = tokio::task::spawn_blocking(move || stats.sample())
            .await
            .unwrap_or_default();
        s.ev = self.ev.fetch_add(1, Ordering::SeqCst) + 1;
        if s.t == 0 {
            s.t = super::SystemClock.now_ms();
        }
        *self.latest.lock().unwrap() = Some((s.clone(), Instant::now()));
        s
    }

    /// `GET /api/state`: reuse a fresh sample, otherwise sample on demand.
    pub async fn current_state(&self) -> State {
        match self.fresh_latest() {
            Some(s) => s,
            None => self.refresh().await,
        }
    }

    /// 1 Hz sampler: sleeps while no SSE client is attached.
    pub async fn run_sampler(self: Arc<Self>) {
        let mut offered = self.phone_app.current();
        loop {
            if self.client_count() == 0 {
                tokio::select! {
                    _ = self.wake.notified() => {}
                    _ = self.cancel.cancelled() => return,
                }
                continue;
            }
            // a new build of the phone app: connected phones hear about it at once
            let app = self.phone_app.current();
            if app != offered {
                offered = app;
                self.publish(SseEvent::Hello(self.info()));
            }
            let s = self.refresh().await;
            self.publish(SseEvent::Stats(s));
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                _ = self.cancel.cancelled() => return,
            }
        }
    }

    /// Replace the config (already validated by the caller): bump `config_rev`, start/stop the LAN
    /// listener if needed, persist, broadcast. Returns the stored config.
    pub async fn replace_config(self: &Arc<Self>, mut new: Config) -> Result<Config, String> {
        let before = self.lan_effective();
        let rev = self.config.read().unwrap().config_rev;
        new.config_rev = rev + 1;
        let after = self.lan_forced || new.lan.enabled;
        if before != after {
            self.set_lan(after).await.map_err(|e| e.to_string())?;
        }
        self.store
            .save_config(&new)
            .map_err(|e| format!("cannot save config: {e}"))?;
        *self.config.write().unwrap() = new.clone();
        self.ctx.widget_data.retain_config(&new);
        self.feeds.set_config(&new);
        self.publish(SseEvent::Config(new.clone()));
        Ok(new)
    }

    /// Start or stop the HTTPS LAN listener.
    pub async fn set_lan(self: &Arc<Self>, on: bool) -> anyhow::Result<()> {
        let mut g = self.lan.lock().await;
        if on == g.is_some() {
            return Ok(());
        }
        if !on {
            if let Some(h) = g.take() {
                h.cancel.cancel();
                let _ = h.task.await;
            }
            *self.lan_addr.lock().unwrap() = None;
            return Ok(());
        }
        let port = self.lan_port.load(Ordering::SeqCst);
        let listener = TcpListener::bind((self.bind_lan, port)).await?;
        let addr = listener.local_addr()?;
        self.lan_port.store(addr.port(), Ordering::SeqCst);
        let acceptor = self.identity.acceptor()?;
        let cancel = self.cancel.child_token();
        let task = tokio::spawn(listen::serve(
            listener,
            router(self.clone(), Kind::Lan),
            Some(acceptor),
            cancel.clone(),
        ));
        *self.lan_addr.lock().unwrap() = Some(addr);
        *g = Some(LanHandle { cancel, task });
        Ok(())
    }
}
