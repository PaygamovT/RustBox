//! Connection manager.
//!
//! Flow (PROTOCOL.md sections 3-4): load stored pairing data -> try the USB
//! endpoint (plain HTTP on `127.0.0.1:<phone_port>`; the first time
//! `GET /api/pair` hands over the key and the Wi-Fi details) -> otherwise the
//! Wi-Fi hosts over pinned TLS -> SSE `/api/stream`. A stalled or closed stream
//! triggers reconnects with backoff while `GET /api/state` is polled.

use std::collections::{HashMap, VecDeque};
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustbox_protocol::{
    check_string, served_feed_ids, ActionRequest, ActionResponse, Config, FeedEvent, Info,
    PairClaimRequest, PairClaimResponse, PairData, SseEvent, SseParser, State, WidgetDataEvent,
    DEFAULT_PHONE_PORT, KEY_HEADER, SSE_STALL_SECS,
};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use crate::core::backoff::Backoff;
use crate::core::engine::{Engine, Plan, Ready};
use crate::core::http::{self, HttpError, Response};
use crate::core::outbox::Outbox;
use crate::core::pairlink::PairLink;
use crate::core::storage::Storage;
use crate::core::tls::{normalize_fingerprint, pinned_connector, server_name};
use crate::core::{voice, wake};

/// What the UI shows as the link status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnState {
    Connecting,
    Usb,
    Wifi,
    Offline,
}

/// Timing knobs; the default is the protocol's. Tests shrink them.
#[derive(Debug, Clone)]
pub struct Timings {
    pub connect: Duration,
    pub request: Duration,
    /// No bytes for this long on the stream means it dropped.
    pub stall: Duration,
    /// Poll interval while the stream is down.
    pub poll: Duration,
    /// After the stream's `config` event: wait this long for the agent to push the
    /// cached feeds, then fetch the ones still missing with `GET /api/feed/<id>`.
    pub feed_grace: Duration,
    pub backoff_base: Duration,
    pub backoff_max: Duration,
}

impl Default for Timings {
    fn default() -> Self {
        Timings {
            connect: Duration::from_secs(3),
            request: Duration::from_secs(5),
            stall: Duration::from_secs(SSE_STALL_SECS),
            poll: Duration::from_secs(2),
            feed_grace: Duration::from_millis(300),
            backoff_base: Duration::from_secs(1),
            backoff_max: Duration::from_secs(10),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ManagerConfig {
    /// The "USB" endpoint: plain HTTP, normally `127.0.0.1:<phone_port>`.
    pub plain_host: String,
    pub plain_port: u16,
    /// Device name sent when claiming a pairing code.
    pub device_name: String,
    pub timings: Timings,
    /// Look for the paired PC in the local network when its stored addresses do not answer.
    pub search_lan: bool,
    /// Updates of the app itself (`None` = this build cannot replace itself).
    pub engine: Option<Arc<Engine>>,
}

impl Default for ManagerConfig {
    fn default() -> Self {
        ManagerConfig {
            plain_host: "127.0.0.1".into(),
            plain_port: DEFAULT_PHONE_PORT,
            device_name: "RustBox phone".into(),
            timings: Timings::default(),
            search_lan: false,
            engine: None,
        }
    }
}

/// Arguments of a pairing-by-code attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimRequest {
    pub hosts: Vec<String>,
    pub port: u16,
    pub code: String,
    /// Pin to this fingerprint; `None` = trust on first use (the UI then shows
    /// the `check` string so the user can compare it with the PC).
    pub fingerprint: Option<String>,
}

impl From<&PairLink> for ClaimRequest {
    fn from(l: &PairLink) -> Self {
        ClaimRequest {
            hosts: l.hosts.clone(),
            port: l.port,
            code: l.code.clone(),
            fingerprint: (!l.fingerprint.is_empty()).then(|| l.fingerprint.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairProgress {
    Idle,
    Working,
    /// `check` is `AB-12-CD`, to compare with the PC.
    Done {
        pc: String,
        check: String,
    },
    Failed(String),
}

/// The agent asked the phone to switch page (`seq` grows with every request).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageRequest {
    pub seq: u64,
    pub page: String,
}

/// Everything the UI needs, copied out under one lock.
#[derive(Debug, Clone)]
pub struct Snapshot {
    /// Bumped on every change.
    pub rev: u64,
    pub conn: ConnState,
    /// True while SSE is flowing (false = polling fallback or offline).
    pub streaming: bool,
    /// Pairing data is stored.
    pub paired: bool,
    pub pc: String,
    pub info: Option<Info>,
    pub state: Option<State>,
    pub config: Option<Config>,
    pub page_request: Option<PageRequest>,
    pub pair: PairProgress,
    pub last_error: String,
    /// Latest event of every feed seen (`feed` events + `GET /api/feed/<id>`).
    pub feeds: HashMap<String, FeedEvent>,
    /// User data of widgets, keyed by `(page id, widget id)`.
    pub widget_data: HashMap<(String, String), WidgetData>,
    /// The wallpaper image the theme asks for (JPEG bytes), once downloaded.
    pub wallpaper: Option<Wallpaper>,
    /// A new version of the app is here: the UI picks the moment to switch.
    pub update: Option<Ready>,
}

/// A downloaded wallpaper and the revision it was fetched for (`theme.wallpaper`).
#[derive(Debug, Clone)]
pub struct Wallpaper {
    pub rev: String,
    pub bytes: Arc<Vec<u8>>,
}

/// Content of one widget's user-data document (`docs/PROTOCOL.md` section 10).
#[derive(Debug, Clone, PartialEq)]
pub struct WidgetData {
    pub rev: u64,
    pub data: Value,
}

/// Merge a feed event into the cache. Duplicates and clearly older samples
/// (lower `rev` AND not newer in time) are ignored; a lower `rev` with a newer
/// timestamp is an agent restart and is accepted.
pub fn merge_feed(feeds: &mut HashMap<String, FeedEvent>, ev: FeedEvent) -> bool {
    if let Some(old) = feeds.get(&ev.id) {
        if old.rev == ev.rev && old.t == ev.t {
            return false;
        }
        if ev.rev < old.rev && ev.t <= old.t {
            return false;
        }
    }
    feeds.insert(ev.id.clone(), ev);
    true
}

/// Active feed ids of the current config that are not cached yet.
pub fn missing_feeds(s: &Snapshot) -> Vec<String> {
    s.config.as_ref().map_or_else(Vec::new, |c| {
        served_feed_ids(c)
            .into_iter()
            .filter(|id| !s.feeds.contains_key(id))
            .collect()
    })
}

impl Snapshot {
    fn new() -> Self {
        Snapshot {
            rev: 0,
            conn: ConnState::Connecting,
            streaming: false,
            paired: false,
            pc: String::new(),
            info: None,
            state: None,
            config: None,
            page_request: None,
            pair: PairProgress::Idle,
            last_error: String::new(),
            feeds: HashMap::new(),
            widget_data: HashMap::new(),
            wallpaper: None,
            update: None,
        }
    }
}

enum Command {
    Claim(ClaimRequest),
    Forget,
    Action(ActionRequest),
    /// `POST path` with a JSON body (answers to permission prompts); failures become toasts.
    Post {
        path: String,
        body: Value,
        label: String,
    },
    PutData {
        page: String,
        widget: String,
        data: Value,
    },
    FetchData {
        page: String,
        widget: String,
    },
    /// The page the panel shows changed.
    Report(String),
}

/// Pause after a fruitless search of the local network; doubles up to the maximum.
const SEARCH_FIRST: Duration = Duration::from_secs(15);
const SEARCH_MAX: Duration = Duration::from_secs(300);

type Toasts = Arc<Mutex<VecDeque<String>>>;

/// Cloneable-by-Arc handle used by the UI thread.
pub struct Handle {
    shared: Arc<Mutex<Snapshot>>,
    tx: mpsc::UnboundedSender<Command>,
    toasts: Toasts,
}

impl Handle {
    pub fn snapshot(&self) -> Snapshot {
        self.shared.lock().unwrap().clone()
    }

    /// Cheap change detector (compare with `Snapshot::rev`).
    pub fn rev(&self) -> u64 {
        self.shared.lock().unwrap().rev
    }

    /// Start pairing with a code (typed on screen or taken from a link).
    pub fn claim(&self, req: ClaimRequest) {
        let _ = self.tx.send(Command::Claim(req));
    }

    /// Drop the stored credentials.
    pub fn forget(&self) {
        let _ = self.tx.send(Command::Forget);
    }

    /// `POST /api/action` in the background. Success is silent; a failure
    /// (transport, HTTP status or `ok:false`) shows up in [`Handle::take_toasts`].
    /// `POST path` with a JSON body; `label` names the call in failure toasts.
    pub fn post(&self, path: &str, body: Value, label: &str) {
        let _ = self.tx.send(Command::Post {
            path: path.to_string(),
            body,
            label: label.to_string(),
        });
    }

    pub fn action(&self, req: ActionRequest) {
        let _ = self.tx.send(Command::Action(req));
    }

    /// `PUT /api/widget-data/<page>/<widget>`. The snapshot is updated at once
    /// (optimistic); a failure is reported through [`Handle::take_toasts`].
    pub fn put_widget_data(&self, page: &str, widget: &str, data: Value) {
        let _ = self.tx.send(Command::PutData {
            page: page.into(),
            widget: widget.into(),
            data,
        });
    }

    /// `GET /api/widget-data/<page>/<widget>` into the snapshot (initial load).
    pub fn fetch_widget_data(&self, page: &str, widget: &str) {
        let _ = self.tx.send(Command::FetchData {
            page: page.into(),
            widget: widget.into(),
        });
    }

    /// Tell the agent which page the panel shows now (editor "current page" per phone).
    pub fn report_page(&self, page: &str) {
        let _ = self.tx.send(Command::Report(page.into()));
    }

    /// Drain pending toast messages (failed actions and data writes).
    pub fn take_toasts(&self) -> Vec<String> {
        self.toasts.lock().unwrap().drain(..).collect()
    }
}

/// Run the manager on a dedicated thread with its own runtime (UI shells).
/// The thread ends when the returned `Handle` is dropped.
pub fn start_thread(storage: Arc<dyn Storage>, cfg: ManagerConfig) -> Handle {
    let (handle, fut) = build(storage, cfg);
    std::thread::Builder::new()
        .name("rustbox-conn".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            rt.block_on(fut);
        })
        .expect("spawn connection thread");
    handle
}

/// Run the manager as a task of the current tokio runtime (tests, embedding).
pub fn spawn(storage: Arc<dyn Storage>, cfg: ManagerConfig) -> Handle {
    let (handle, fut) = build(storage, cfg);
    tokio::spawn(fut);
    handle
}

fn build(
    storage: Arc<dyn Storage>,
    cfg: ManagerConfig,
) -> (Handle, impl std::future::Future<Output = ()> + Send) {
    let shared = Arc::new(Mutex::new(Snapshot::new()));
    let (tx, rx) = mpsc::unbounded_channel();
    let toasts: Toasts = Arc::default();
    let mgr = Manager {
        shared: shared.clone(),
        rx,
        storage,
        cfg,
        alive: true,
        link: None,
        voice_link: watch::Sender::new(None),
        last_page: String::new(),
        toasts: toasts.clone(),
        outbox: Arc::default(),
        pool: Arc::default(),
    };
    (Handle { shared, tx, toasts }, mgr.run())
}

// ---------------------------------------------------------------------------

trait AsyncStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncStream for T {}
type BoxStream = Box<dyn AsyncStream>;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Endpoint {
    Plain {
        host: String,
        port: u16,
    },
    Tls {
        host: String,
        port: u16,
        fingerprint: String,
    },
}

impl Endpoint {
    fn kind(&self) -> ConnState {
        match self {
            Endpoint::Plain { .. } => ConnState::Usb,
            Endpoint::Tls { .. } => ConnState::Wifi,
        }
    }

    fn host_header(&self) -> String {
        match self {
            Endpoint::Plain { host, port } | Endpoint::Tls { host, port, .. } => {
                format!("{host}:{port}")
            }
        }
    }

    async fn connect(&self, t: &Timings) -> Result<BoxStream, HttpError> {
        let fut = async {
            match self {
                Endpoint::Plain { host, port } => {
                    let tcp = TcpStream::connect((host.as_str(), *port)).await?;
                    let _ = tcp.set_nodelay(true);
                    Ok::<BoxStream, HttpError>(Box::new(tcp))
                }
                Endpoint::Tls {
                    host,
                    port,
                    fingerprint,
                } => {
                    let tcp = TcpStream::connect((host.as_str(), *port)).await?;
                    let _ = tcp.set_nodelay(true);
                    let (connector, _) = pinned_connector(Some(fingerprint));
                    let tls = connector.connect(server_name(host), tcp).await?;
                    Ok::<BoxStream, HttpError>(Box::new(tls))
                }
            }
        };
        tokio::time::timeout(t.connect, fut)
            .await
            .map_err(|_| HttpError::Timeout)?
    }

    fn headers(key: Option<&str>) -> Vec<(&'static str, &str)> {
        key.map(|k| vec![(KEY_HEADER, k)]).unwrap_or_default()
    }

    async fn get(&self, t: &Timings, path: &str, key: Option<&str>) -> Result<Vec<u8>, HttpError> {
        self.call(t, "GET", path, key, None).await
    }

    async fn call(
        &self,
        t: &Timings,
        method: &str,
        path: &str,
        key: Option<&str>,
        body: Option<&str>,
    ) -> Result<Vec<u8>, HttpError> {
        let stream = self.connect(t).await?;
        let req = http::build_request(method, path, &self.host_header(), &Self::headers(key), body);
        http::request(stream, &req, t.request).await
    }

    /// A big file of exactly `size` bytes; the time allowed grows with it (at least 200 KB/s).
    async fn download(
        &self,
        t: &Timings,
        path: &str,
        key: &str,
        size: usize,
    ) -> Result<Vec<u8>, HttpError> {
        let limit = t.request + Duration::from_secs(30 + size as u64 / 200_000);
        let fut = async {
            let stream = self.connect(t).await?;
            let req = http::build_request(
                "GET",
                path,
                &self.host_header(),
                &Self::headers(Some(key)),
                None,
            );
            let mut resp = http::send(stream, &req).await?;
            let body = resp.read_at_most(size).await?;
            match resp.head.status {
                200 => Ok(body),
                code => Err(HttpError::Status(
                    code,
                    String::from_utf8_lossy(&body).into_owned(),
                )),
            }
        };
        tokio::time::timeout(limit, fut)
            .await
            .map_err(|_| HttpError::Timeout)?
    }

    /// Like [`Endpoint::call`] over a connection of `pool`, which saves the TLS handshake.
    async fn call_pooled(
        &self,
        pool: &Pool,
        t: &Timings,
        path: &str,
        key: &str,
        body: &str,
    ) -> Result<Vec<u8>, HttpError> {
        let mut headers = Self::headers(Some(key));
        headers.push(("Connection", "keep-alive"));
        let req = http::build_request("POST", path, &self.host_header(), &headers, Some(body));
        let kept = {
            let mut p = pool.lock().unwrap();
            p.retain(|k| k.since.elapsed() < POOL_IDLE);
            p.iter()
                .position(|k| k.endpoint == *self)
                .map(|i| p.swap_remove(i).stream)
        };
        let mut result = None;
        if let Some(stream) = kept {
            match http::request_keep(stream, &req, t.request).await {
                // the agent closed the idle connection meanwhile
                Err((_, true)) => {}
                r => result = Some(r),
            }
        }
        let result = match result {
            Some(r) => r,
            None => http::request_keep(self.connect(t).await?, &req, t.request).await,
        };
        let (body, stream) = result.map_err(|(e, _)| e)?;
        if let Some(stream) = stream {
            pool.lock().unwrap().push(Kept {
                endpoint: self.clone(),
                stream,
                since: Instant::now(),
            });
        }
        Ok(body)
    }

    async fn open_stream(&self, t: &Timings, key: &str) -> Result<Response<BoxStream>, HttpError> {
        let fut = async {
            let stream = self.connect(t).await?;
            let mut headers = Self::headers(Some(key));
            headers.push(("Accept", "text/event-stream"));
            let req =
                http::build_request("GET", "/api/stream", &self.host_header(), &headers, None);
            let mut resp = http::send(stream, &req).await?;
            if resp.head.status != 200 {
                let body = resp.read_all().await.unwrap_or_default();
                return Err(HttpError::Status(
                    resp.head.status,
                    String::from_utf8_lossy(&body).into_owned(),
                ));
            }
            Ok(resp)
        };
        tokio::time::timeout(t.request, fut)
            .await
            .map_err(|_| HttpError::Timeout)?
    }
}

/// An open connection waiting for the next action.
struct Kept {
    endpoint: Endpoint,
    stream: BoxStream,
    since: Instant,
}

type Pool = Mutex<Vec<Kept>>;
const POOL_IDLE: Duration = Duration::from_secs(20);

/// The /24 around `own`, without `own` itself; empty unless it is a private address.
fn neighbours(own: Ipv4Addr) -> Vec<String> {
    if !own.is_private() {
        return Vec::new();
    }
    let [a, b, c, d] = own.octets();
    (1..=254)
        .filter(|h| *h != d)
        .map(|h| Ipv4Addr::new(a, b, c, h).to_string())
        .collect()
}

/// This device's address in the local network. Nothing is sent: connecting a UDP socket only
/// picks the route.
async fn own_ip() -> Option<Ipv4Addr> {
    let s = tokio::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .await
        .ok()?;
    s.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).await.ok()?;
    match s.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) => Some(ip),
        std::net::IpAddr::V6(_) => None,
    }
}

/// Find the paired PC among `hosts`: the one that answers on `port` with the pinned certificate.
/// No key is sent, so other machines learn nothing.
async fn find_pc(hosts: Vec<String>, port: u16, fingerprint: &str, t: &Timings) -> Option<String> {
    let mut tasks = tokio::task::JoinSet::new();
    let room = Arc::new(tokio::sync::Semaphore::new(64));
    for host in hosts {
        let (t, room) = (t.clone(), room.clone());
        let ep = Endpoint::Tls {
            host: host.clone(),
            port,
            fingerprint: fingerprint.to_string(),
        };
        tasks.spawn(async move {
            let _slot = room.acquire().await.ok()?;
            let quick = t.connect.min(Duration::from_millis(1500));
            let ok = tokio::time::timeout(quick, ep.connect(&t)).await;
            matches!(ok, Ok(Ok(_))).then_some(host)
        });
    }
    while let Some(r) = tasks.join_next().await {
        if let Ok(Some(host)) = r {
            return Some(host);
        }
    }
    None
}

/// Keeps the voice call up while the user wants one: connects over the current link and
/// reconnects after every drop. Ends with the manager.
async fn voice_task(mut link: watch::Receiver<Option<(Endpoint, String)>>, t: Timings) {
    let v = voice::voice();
    loop {
        while !v.wanted() {
            tokio::select! {
                _ = v.changed() => {}
                r = link.changed() => if r.is_err() { return },
            }
        }
        let current = link.borrow_and_update().clone();
        if let Some((ep, key)) = current {
            let call = async {
                let stream = ep.connect(&t).await?;
                voice::run_call(v, stream, &ep.host_header(), &key).await
            };
            tokio::select! {
                r = call => if let Err(e) = r { v.set_error(describe_error(&e)) },
                // the panel moved to another link (cable unplugged): follow it
                r = link.changed() => if r.is_err() { v.disconnected(); return },
            }
            v.disconnected();
        }
        if v.wanted() {
            tokio::time::sleep(Duration::from_millis(700)).await;
        }
        if link.has_changed().is_err() {
            return;
        }
    }
}

fn is_unauthorized(e: &HttpError) -> bool {
    matches!(e, HttpError::Status(401 | 403, _))
}

struct Manager {
    shared: Arc<Mutex<Snapshot>>,
    rx: mpsc::UnboundedReceiver<Command>,
    storage: Arc<dyn Storage>,
    cfg: ManagerConfig,
    alive: bool,
    /// Endpoint + key that last worked; actions and data writes go there.
    link: Option<(Endpoint, String)>,
    /// The same link for the voice call, which lives in its own task.
    voice_link: watch::Sender<Option<(Endpoint, String)>>,
    /// Last page reported by the UI (re-sent after every reconnect).
    last_page: String,
    toasts: Toasts,
    outbox: Arc<Mutex<Outbox>>,
    pool: Arc<Pool>,
}

/// Human text of a failed request (`{"error": "..."}` bodies are unwrapped).
fn describe_error(e: &HttpError) -> String {
    match e {
        HttpError::Status(code, body) => serde_json::from_str::<Value>(body)
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_string))
            .unwrap_or_else(|| format!("http {code}")),
        other => other.to_string(),
    }
}

fn push_toast(toasts: &Toasts, msg: String) {
    let mut q = toasts.lock().unwrap();
    if q.len() >= 16 {
        q.pop_front();
    }
    q.push_back(msg);
    drop(q);
    wake::changed();
}

/// Update a snapshot shared with a spawned task.
fn update_shared(shared: &Mutex<Snapshot>, f: impl FnOnce(&mut Snapshot)) {
    let mut s = shared.lock().unwrap();
    f(&mut s);
    s.rev += 1;
    drop(s);
    wake::changed();
}

async fn fetch_feed(ep: &Endpoint, t: &Timings, key: &str, id: &str) -> Option<FeedEvent> {
    let path = format!("/api/feed/{}", http::url_encode(id));
    let body = ep.get(t, &path, Some(key)).await.ok()?;
    serde_json::from_slice(&body).ok()
}

impl Manager {
    fn update(&self, f: impl FnOnce(&mut Snapshot)) {
        let mut s = self.shared.lock().unwrap();
        f(&mut s);
        s.rev += 1;
        drop(s);
        wake::changed();
    }

    fn set_conn(&self, conn: ConnState, streaming: bool) {
        self.update(|s| {
            s.conn = conn;
            s.streaming = streaming;
        });
    }

    fn set_link(&mut self, ep: &Endpoint, key: &str) {
        let link = Some((ep.clone(), key.to_string()));
        self.voice_link.send_if_modified(|old| {
            let changed = *old != link;
            if changed {
                old.clone_from(&link);
            }
            changed
        });
        self.link = link;
    }

    fn plain(&self) -> Endpoint {
        Endpoint::Plain {
            host: self.cfg.plain_host.clone(),
            port: self.cfg.plain_port,
        }
    }

    /// USB first, then each Wi-Fi host that has a pinned fingerprint.
    fn candidates(&self, creds: &PairData) -> Vec<Endpoint> {
        let mut v = vec![self.plain()];
        let fp = normalize_fingerprint(&creds.fingerprint);
        if !fp.is_empty() {
            for h in &creds.hosts {
                v.push(Endpoint::Tls {
                    host: h.clone(),
                    port: creds.port,
                    fingerprint: fp.clone(),
                });
            }
        }
        v
    }

    fn load_creds(&self) -> Option<PairData> {
        let creds = self.storage.load();
        self.update(|s| {
            s.paired = creds.is_some();
            if let Some(c) = &creds {
                s.pc = c.pc.clone();
            }
        });
        creds
    }

    async fn run(mut self) {
        let t = self.cfg.timings.clone();
        let mut backoff = Backoff::new(t.backoff_base, t.backoff_max);
        tokio::spawn(voice_task(self.voice_link.subscribe(), t.clone()));
        let (mut search_at, mut search_wait) = (Instant::now(), SEARCH_FIRST);
        while self.alive {
            self.drain_commands().await;
            let mut creds = self.load_creds();
            if creds.is_none() {
                creds = self.fetch_usb_pair().await;
            }
            let mut connected = false;
            if let Some(c) = creds {
                for ep in self.candidates(&c) {
                    if !self.alive {
                        return;
                    }
                    let out = self.run_stream(&ep, &c.key, &mut backoff).await;
                    if out.unauthorized && ep.kind() == ConnState::Usb {
                        // The agent forgot our key; ask the USB tunnel for a new one.
                        let _ = self.storage.clear();
                        self.load_creds();
                    }
                    if out.connected || out.unauthorized {
                        connected = true;
                        break;
                    }
                }
            }
            if !self.alive {
                return;
            }
            self.set_conn(ConnState::Offline, false);
            if connected {
                search_wait = SEARCH_FIRST;
                search_at = Instant::now();
            } else if self.cfg.search_lan && Instant::now() >= search_at {
                // the router may have given the PC a new address
                if self.search_pc().await {
                    continue;
                }
                search_at = Instant::now() + search_wait;
                search_wait = (search_wait * 2).min(SEARCH_MAX);
            }
            let delay = backoff.next_delay();
            self.down_phase(delay).await;
        }
    }

    /// Look for the paired PC in the phone's network and remember its new address.
    async fn search_pc(&self) -> bool {
        let Some(mut creds) = self.storage.load() else {
            return false;
        };
        let fp = normalize_fingerprint(&creds.fingerprint);
        let Some(own) = own_ip().await.filter(|_| !fp.is_empty()) else {
            return false;
        };
        let hosts = neighbours(own)
            .into_iter()
            .filter(|h| !creds.hosts.contains(h))
            .collect();
        let Some(host) = find_pc(hosts, creds.port, &fp, &self.cfg.timings).await else {
            return false;
        };
        creds.hosts.insert(0, host);
        creds.hosts.truncate(8);
        if let Err(e) = self.storage.save(&creds) {
            self.update(|s| s.last_error = format!("saving pairing data: {e}"));
        }
        true
    }

    /// While the stream is down: poll `/api/state` every `poll` until `delay` passed.
    async fn down_phase(&mut self, delay: Duration) {
        let deadline = Instant::now() + delay;
        let poll = self.cfg.timings.poll;
        while self.alive {
            if let Some(c) = self.storage.load() {
                self.poll_once(&c).await;
            }
            self.drain_commands().await;
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            self.sleep_or_command(poll.min(left)).await;
            if Instant::now() >= deadline {
                break;
            }
        }
    }

    async fn poll_once(&mut self, creds: &PairData) {
        let t = self.cfg.timings.clone();
        for ep in self.candidates(creds) {
            match ep.get(&t, "/api/state", Some(&creds.key)).await {
                Ok(body) => {
                    if let Ok(state) = serde_json::from_slice::<State>(&body) {
                        self.update(|s| {
                            s.state = Some(state);
                            s.conn = ep.kind();
                            s.streaming = false;
                        });
                        self.set_link(&ep, &creds.key);
                        self.fetch_config_if_missing(&ep, &creds.key).await;
                        self.poll_feeds(&ep, &creds.key).await;
                        return;
                    }
                }
                Err(e) => self.update(|s| s.last_error = e.to_string()),
            }
        }
        self.set_conn(ConnState::Offline, false);
    }

    /// Poll fallback: refresh every active feed over plain requests.
    async fn poll_feeds(&self, ep: &Endpoint, key: &str) {
        let ids: Vec<String> = {
            let s = self.shared.lock().unwrap();
            s.config
                .as_ref()
                .map(|c| served_feed_ids(c).into_iter().collect())
                .unwrap_or_default()
        };
        for id in ids {
            if let Some(ev) = fetch_feed(ep, &self.cfg.timings, key, &id).await {
                self.update(|s| {
                    merge_feed(&mut s.feeds, ev);
                });
            }
        }
    }

    /// After a config event on the stream: give the agent `feed_grace` to push
    /// its cached feeds, then fetch whatever is still missing.
    fn spawn_fetch_missing(&self, ep: Endpoint, key: String) {
        let shared = self.shared.clone();
        let t = self.cfg.timings.clone();
        tokio::spawn(async move {
            tokio::time::sleep(t.feed_grace).await;
            let ids = missing_feeds(&shared.lock().unwrap());
            for id in ids {
                if let Some(ev) = fetch_feed(&ep, &t, &key, &id).await {
                    update_shared(&shared, |s| {
                        merge_feed(&mut s.feeds, ev);
                    });
                }
            }
        });
    }

    async fn fetch_config_if_missing(&self, ep: &Endpoint, key: &str) {
        if self.shared.lock().unwrap().config.is_some() {
            return;
        }
        if let Ok(body) = ep.get(&self.cfg.timings, "/api/config", Some(key)).await {
            if let Ok(cfg) = serde_json::from_slice::<Config>(&body) {
                self.update(|s| s.config = Some(cfg));
            }
        }
    }

    /// First-time USB handshake: `GET /api/pair` returns key + Wi-Fi details.
    async fn fetch_usb_pair(&mut self) -> Option<PairData> {
        let ep = self.plain();
        match ep.get(&self.cfg.timings, "/api/pair", None).await {
            Ok(body) => {
                let data: PairData = serde_json::from_slice(&body).ok()?;
                if data.key.is_empty() {
                    return None;
                }
                if let Err(e) = self.storage.save(&data) {
                    self.update(|s| s.last_error = format!("saving pairing data: {e}"));
                }
                self.load_creds();
                Some(data)
            }
            Err(e) => {
                self.update(|s| s.last_error = e.to_string());
                None
            }
        }
    }

    async fn run_stream(
        &mut self,
        ep: &Endpoint,
        key: &str,
        backoff: &mut Backoff,
    ) -> StreamOutcome {
        let t = self.cfg.timings.clone();
        self.set_conn(ConnState::Connecting, false);
        let mut resp = match ep.open_stream(&t, key).await {
            Ok(r) => r,
            Err(e) => {
                let unauthorized = is_unauthorized(&e);
                self.update(|s| s.last_error = e.to_string());
                return StreamOutcome {
                    connected: false,
                    unauthorized,
                };
            }
        };
        backoff.reset();
        self.set_link(ep, key);
        self.set_conn(ep.kind(), true);
        self.spawn_report();
        let mut parser = SseParser::new();
        let mut tail: Vec<u8> = Vec::new();
        while self.alive {
            tokio::select! {
                read = tokio::time::timeout(t.stall, resp.read_body()) => {
                    let bytes = match read {
                        Ok(Ok(Some(b))) => b,
                        Ok(Ok(None)) => break,
                        Ok(Err(e)) => {
                            self.update(|s| s.last_error = e.to_string());
                            break;
                        }
                        Err(_) => {
                            self.update(|s| s.last_error = "stream stalled".into());
                            break;
                        }
                    };
                    tail.extend_from_slice(&bytes);
                    let text = take_utf8(&mut tail);
                    for raw in parser.push(&text) {
                        if let Ok(ev) = raw.parse() {
                            let is_config = matches!(ev, SseEvent::Config(_));
                            if let SseEvent::Hello(info) = &ev {
                                self.spawn_update(ep.clone(), key.to_string(), info);
                            }
                            self.apply(ev);
                            if is_config {
                                self.spawn_fetch_missing(ep.clone(), key.to_string());
                                self.spawn_wallpaper(ep.clone(), key.to_string());
                            }
                        }
                    }
                }
                cmd = self.rx.recv() => self.on_command(cmd).await,
            }
        }
        self.set_conn(ConnState::Offline, false);
        StreamOutcome {
            connected: true,
            unauthorized: false,
        }
    }

    fn apply(&self, ev: SseEvent) {
        self.update(|s| match ev {
            SseEvent::Hello(info) => s.info = Some(info),
            SseEvent::Stats(state) => s.state = Some(state),
            SseEvent::Config(cfg) => {
                let active = served_feed_ids(&cfg);
                s.feeds.retain(|id, _| active.contains(id));
                s.config = Some(cfg);
            }
            SseEvent::Page(p) => {
                let seq = s.page_request.as_ref().map_or(0, |r| r.seq) + 1;
                s.page_request = Some(PageRequest { seq, page: p.page });
            }
            SseEvent::Feed(ev) => {
                merge_feed(&mut s.feeds, ev);
            }
            SseEvent::WidgetData(WidgetDataEvent {
                page,
                widget,
                rev,
                data,
            }) => {
                s.widget_data
                    .insert((page, widget), WidgetData { rev, data });
            }
        });
    }

    /// Serve queued commands without waiting (connect attempts can take seconds).
    async fn drain_commands(&mut self) {
        loop {
            match self.rx.try_recv() {
                Ok(cmd) => self.on_command(Some(cmd)).await,
                Err(mpsc::error::TryRecvError::Empty) => return,
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    self.alive = false;
                    return;
                }
            }
        }
    }

    async fn sleep_or_command(&mut self, d: Duration) {
        tokio::select! {
            _ = tokio::time::sleep(d) => {}
            cmd = self.rx.recv() => self.on_command(cmd).await,
        }
    }

    async fn on_command(&mut self, cmd: Option<Command>) {
        match cmd {
            None => self.alive = false,
            Some(Command::Forget) => {
                let _ = self.storage.clear();
                self.update(|s| {
                    s.paired = false;
                    s.pc.clear();
                    s.pair = PairProgress::Idle;
                });
            }
            Some(Command::Action(req)) => self.spawn_action(req),
            Some(Command::Post { path, body, label }) => self.spawn_post(path, body, label),
            Some(Command::PutData { page, widget, data }) => self.spawn_put(page, widget, data),
            Some(Command::FetchData { page, widget }) => self.spawn_fetch_data(page, widget),
            Some(Command::Report(page)) => {
                if page != self.last_page {
                    self.last_page = page;
                    self.spawn_report();
                }
            }
            Some(Command::Claim(req)) => {
                self.update(|s| s.pair = PairProgress::Working);
                let result = self.claim(&req).await;
                self.update(|s| {
                    s.pair = match result {
                        Ok((pc, check)) => PairProgress::Done { pc, check },
                        Err(e) => PairProgress::Failed(e),
                    }
                });
                self.load_creds();
            }
        }
    }

    fn spawn_post(&self, path: String, body: Value, label: String) {
        let Some((ep, key)) = self.link.clone() else {
            push_toast(&self.toasts, format!("{label}: not connected"));
            return;
        };
        let (t, toasts) = (self.cfg.timings.clone(), self.toasts.clone());
        tokio::spawn(async move {
            let body = body.to_string();
            if let Err(e) = ep.call(&t, "POST", &path, Some(&key), Some(&body)).await {
                push_toast(&toasts, format!("{label}: {}", describe_error(&e)));
            }
        });
    }

    /// Actions of one control are sent in order by one task (see [`Outbox`]).
    fn spawn_action(&self, req: ActionRequest) {
        let Some((ep, key)) = self.link.clone() else {
            push_toast(&self.toasts, format!("{}: not connected", req.action));
            return;
        };
        let Some(lane) = self.outbox.lock().unwrap().push(req) else {
            return;
        };
        let (t, toasts) = (self.cfg.timings.clone(), self.toasts.clone());
        let (outbox, pool) = (self.outbox.clone(), self.pool.clone());
        tokio::spawn(async move {
            loop {
                let Some(req) = outbox.lock().unwrap().next(&lane) else {
                    return;
                };
                let body = serde_json::to_string(&req).unwrap_or_default();
                let fail = |why: String| push_toast(&toasts, format!("{}: {why}", req.action));
                match ep.call_pooled(&pool, &t, "/api/action", &key, &body).await {
                    Ok(bytes) => match serde_json::from_slice::<ActionResponse>(&bytes) {
                        Ok(r) if !r.ok => fail(r.error.unwrap_or_else(|| "failed".into())),
                        Ok(_) => {}
                        Err(_) => fail("bad response".into()),
                    },
                    Err(e) => fail(describe_error(&e)),
                }
            }
        });
    }

    /// `POST /api/phone/report`: device name and current page (best effort, silent on failure).
    fn spawn_report(&self) {
        let Some((ep, key)) = self.link.clone() else {
            return;
        };
        let body = serde_json::json!({
            "name": self.cfg.device_name,
            "page": self.last_page,
            "app": self.cfg.engine.as_ref().map(|e| e.running.clone()),
        })
        .to_string();
        let t = self.cfg.timings.clone();
        tokio::spawn(async move {
            let _ = ep
                .call(&t, "POST", "/api/phone/report", Some(&key), Some(&body))
                .await;
        });
    }

    /// Fetch the app version the agent offers when it is not the running one. A failed download is
    /// tried again after the next connect or announcement.
    fn spawn_update(&self, ep: Endpoint, key: String, info: &Info) {
        let (Some(engine), Some(offer)) = (self.cfg.engine.clone(), info.phone_app.clone()) else {
            return;
        };
        let plan = engine.plan(&offer);
        if plan == Plan::Nothing || !engine.start() {
            return;
        }
        let (t, shared) = (self.cfg.timings.clone(), self.shared.clone());
        tokio::spawn(async move {
            let (path, size) = match plan {
                Plan::Library => ("/api/phone-app/lib", offer.lib_size),
                _ => ("/api/phone-app/apk", offer.apk_size),
            };
            let ready = match ep.download(&t, path, &key, size as usize).await {
                // hashing and writing 10 MB takes a moment: not on the network thread
                Ok(bytes) => tokio::task::spawn_blocking({
                    let engine = engine.clone();
                    move || match plan {
                        Plan::Library => engine
                            .store_library(&bytes, &offer.lib_sha256)
                            .map(|()| Ready::Restart),
                        _ => engine
                            .store_package(&bytes, &offer.apk_sha256)
                            .map(Ready::Install),
                    }
                })
                .await
                .unwrap_or_else(|e| Err(std::io::Error::other(e)))
                .map_err(|e| e.to_string()),
                Err(e) => Err(describe_error(&e)),
            };
            engine.done();
            update_shared(&shared, |s| match ready {
                Ok(r) => s.update = Some(r),
                Err(e) => s.last_error = format!("app update: {e}"),
            });
        });
    }

    /// Download the wallpaper when `theme.wallpaper` names a revision we do not hold (and drop
    /// it when the theme has none).
    fn spawn_wallpaper(&self, ep: Endpoint, key: String) {
        let (t, shared) = (self.cfg.timings.clone(), self.shared.clone());
        tokio::spawn(async move {
            let want = {
                let s = shared.lock().unwrap();
                s.config
                    .as_ref()
                    .map(|c| c.theme.wallpaper.clone())
                    .unwrap_or_default()
            };
            let have = shared
                .lock()
                .unwrap()
                .wallpaper
                .as_ref()
                .map(|w| w.rev.clone());
            if want.is_empty() {
                if have.is_some() {
                    update_shared(&shared, |s| s.wallpaper = None);
                }
                return;
            }
            if have.as_deref() == Some(want.as_str()) {
                return;
            }
            if let Ok(bytes) = ep.get(&t, "/api/wallpaper", Some(&key)).await {
                update_shared(&shared, |s| {
                    s.wallpaper = Some(Wallpaper {
                        rev: want,
                        bytes: Arc::new(bytes),
                    })
                });
            }
        });
    }

    fn data_path(page: &str, widget: &str) -> String {
        format!(
            "/api/widget-data/{}/{}",
            http::url_encode(page),
            http::url_encode(widget)
        )
    }

    fn spawn_put(&self, page: String, widget: String, data: Value) {
        self.update(|s| {
            let rev = s
                .widget_data
                .get(&(page.clone(), widget.clone()))
                .map_or(0, |d| d.rev);
            s.widget_data.insert(
                (page.clone(), widget.clone()),
                WidgetData {
                    rev,
                    data: data.clone(),
                },
            );
        });
        let Some((ep, key)) = self.link.clone() else {
            push_toast(&self.toasts, "widget data: not connected".into());
            return;
        };
        let (t, toasts) = (self.cfg.timings.clone(), self.toasts.clone());
        tokio::spawn(async move {
            let body = serde_json::to_string(&data).unwrap_or_default();
            let path = Self::data_path(&page, &widget);
            if let Err(e) = ep.call(&t, "PUT", &path, Some(&key), Some(&body)).await {
                push_toast(&toasts, format!("widget data: {}", describe_error(&e)));
            }
        });
    }

    fn spawn_fetch_data(&self, page: String, widget: String) {
        let Some((ep, key)) = self.link.clone() else {
            return;
        };
        let (t, shared) = (self.cfg.timings.clone(), self.shared.clone());
        tokio::spawn(async move {
            let path = Self::data_path(&page, &widget);
            let Ok(body) = ep.get(&t, &path, Some(&key)).await else {
                return;
            };
            if let Ok(data) = serde_json::from_slice::<Value>(&body) {
                update_shared(&shared, |s| {
                    let e = s.widget_data.entry((page, widget)).or_insert(WidgetData {
                        rev: 0,
                        data: Value::Null,
                    });
                    // Never overwrite something newer delivered by SSE meanwhile.
                    if e.rev == 0 {
                        e.data = data;
                    }
                });
            }
        });
    }

    /// `POST /api/pair/claim` over pinned TLS; stores the result on success.
    async fn claim(&self, req: &ClaimRequest) -> Result<(String, String), String> {
        let body = serde_json::to_string(&PairClaimRequest {
            code: req.code.trim().to_string(),
            device: self.cfg.device_name.clone(),
        })
        .map_err(|e| e.to_string())?;
        let t = &self.cfg.timings;
        let mut last = "no host to try".to_string();
        for host in &req.hosts {
            let attempt = async {
                let tcp = TcpStream::connect((host.as_str(), req.port)).await?;
                let (connector, verifier) = pinned_connector(req.fingerprint.as_deref());
                let tls = connector.connect(server_name(host), tcp).await?;
                let head = format!("{host}:{}", req.port);
                let r = http::build_request("POST", "/api/pair/claim", &head, &[], Some(&body));
                let out = http::request(tls, &r, t.request).await?;
                Ok::<_, HttpError>((out, verifier.seen()))
            };
            let result = tokio::time::timeout(t.connect + t.request, attempt).await;
            let (out, seen) = match result {
                Ok(Ok(v)) => v,
                Ok(Err(e @ HttpError::Status(..))) => return Err(e.to_string()),
                Ok(Err(e)) => {
                    last = format!("{host}: {e}");
                    continue;
                }
                Err(_) => {
                    last = format!("{host}: timeout");
                    continue;
                }
            };
            let resp: PairClaimResponse =
                serde_json::from_slice(&out).map_err(|e| format!("bad claim response: {e}"))?;
            if resp.key.is_empty() {
                return Err("agent returned no key".into());
            }
            let fingerprint = req
                .fingerprint
                .as_deref()
                .map(normalize_fingerprint)
                .or(seen)
                .unwrap_or_default();
            let data = PairData {
                pc: resp.name.clone(),
                hosts: req.hosts.clone(),
                port: req.port,
                fingerprint: fingerprint.clone(),
                key: resp.key,
            };
            self.storage.save(&data).map_err(|e| e.to_string())?;
            return Ok((resp.name, check_string(&fingerprint)));
        }
        Err(last)
    }
}

struct StreamOutcome {
    connected: bool,
    unauthorized: bool,
}

/// Remove and return the longest valid UTF-8 prefix of `buf`, keeping an
/// incomplete trailing sequence for the next read.
fn take_utf8(buf: &mut Vec<u8>) -> String {
    match std::str::from_utf8(buf) {
        Ok(s) => {
            let s = s.to_string();
            buf.clear();
            s
        }
        Err(e) if e.error_len().is_none() => {
            let n = e.valid_up_to();
            let s = String::from_utf8_lossy(&buf[..n]).into_owned();
            buf.drain(..n);
            s
        }
        Err(_) => {
            let s = String::from_utf8_lossy(buf).into_owned();
            buf.clear();
            s
        }
    }
}

#[cfg(test)]
mod tests;
