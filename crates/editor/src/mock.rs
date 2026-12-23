//! In-memory mock of the agent API, for developing and testing the editor without the agent.
//!
//! Mirrors the local-listener routes of `docs/PROTOCOL.md`: info, config (GET/PUT with
//! `Config::validate`), templates, widgets, state, SSE stream, latency and fake pairing, plus the
//! protocol v2 platform endpoints: feeds (only the `demo` provider exists), actions (`demo.bump`),
//! widget data and secrets (in memory), and the `feed` / `widget_data` SSE events.

use std::{
    collections::{BTreeMap, HashMap},
    convert::Infallible,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    extract::{Path, State as AxState},
    http::StatusCode,
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use futures_util::{stream, Stream, StreamExt};
use rustbox_protocol::{
    active_feed_ids, builtin_templates, builtin_widget_defs, check_string, split_feed_id,
    widget_def, ActionRequest, ActionResponse, Config, Cpu, Disk, FeedEvent, FeedInfo, Info, Net,
    NetIface, PairStart, Ping, Ram, SecretPut, SecretsList, State, WidgetDataEvent, WidgetDef,
};
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_stream::wrappers::{BroadcastStream, IntervalStream};

const PC_NAME: &str = "MOCK-PC";
const PAIR_TTL_MS: u64 = 120_000;
/// Largest accepted widget-data body (protocol section 10).
const MAX_WIDGET_DATA: usize = 64 * 1024;
const DEMO_INTERVAL_MS: u64 = 1000;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Random-walk generator of fake [`State`] values.
pub struct Sim {
    seed: u64,
    ev: u64,
    cpu: f64,
    ram: f64,
    disk: f64,
    down: f64,
    up: f64,
    ping: f64,
    started: u64,
}

impl Default for Sim {
    fn default() -> Self {
        Sim {
            seed: 0x9E37_79B9_7F4A_7C15 ^ now_ms(),
            ev: 0,
            cpu: 25.0,
            ram: 50.0,
            disk: 40.0,
            down: 200_000.0,
            up: 30_000.0,
            ping: 14.0,
            started: now_ms(),
        }
    }
}

impl Sim {
    /// Uniform in [-1, 1].
    fn rnd(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }

    fn walk(&mut self, v: f64, step: f64, lo: f64, hi: f64) -> f64 {
        (v + self.rnd() * step).clamp(lo, hi)
    }

    /// Next sample; `ping_host` is echoed back in `ping.host`.
    pub fn next_state(&mut self, ping_host: &str) -> State {
        self.ev += 1;
        self.cpu = self.walk(self.cpu, 12.0, 1.0, 99.0);
        self.ram = self.walk(self.ram, 1.5, 20.0, 95.0);
        self.disk = self.walk(self.disk, 0.05, 10.0, 95.0);
        self.down = self.walk(self.down, 400_000.0, 0.0, 12_000_000.0);
        self.up = self.walk(self.up, 80_000.0, 0.0, 3_000_000.0);
        self.ping = self.walk(self.ping, 6.0, 3.0, 120.0);
        let cores: Vec<f64> = (0..4)
            .map(|_| (self.cpu + self.rnd() * 15.0).clamp(0.0, 100.0))
            .collect();
        let total_ram: u64 = 16 * 1024 * 1024 * 1024;
        let unreachable = self.ev.is_multiple_of(41);
        let t = now_ms();
        State {
            ev: self.ev,
            t,
            cpu: Cpu {
                total: self.cpu,
                cores,
                freq_mhz: Some(3600),
                temp_c: None,
            },
            ram: Ram {
                used: (total_ram as f64 * self.ram / 100.0) as u64,
                total: total_ram,
                percent: self.ram,
            },
            disks: vec![Disk {
                name: "C:".into(),
                mount: "C:\\".into(),
                used: 5.0e11 * self.disk / 100.0,
                total: 5.0e11,
                percent: self.disk,
                read_bps: self.down / 4.0,
                write_bps: self.up / 2.0,
            }],
            net: Net {
                down_bps: self.down,
                up_bps: self.up,
                ifaces: vec![NetIface {
                    name: "Ethernet".into(),
                    down_bps: self.down,
                    up_bps: self.up,
                }],
            },
            ping: Ping {
                host: ping_host.into(),
                ms: if unreachable { None } else { Some(self.ping) },
            },
            uptime_s: t.saturating_sub(self.started) / 1000 + 12_345,
        }
    }
}

struct Pairing {
    start: PairStart,
    cancelled: bool,
}

struct Inner {
    config: Mutex<Config>,
    sim: Mutex<Sim>,
    pairing: Mutex<Option<Pairing>>,
    attempts: Mutex<u32>,
    cfg_tx: broadcast::Sender<Config>,
    /// `(event name, JSON payload)` for `feed` and `widget_data`.
    ev_tx: broadcast::Sender<(String, String)>,
    demo_n: Mutex<u64>,
    feeds: Mutex<HashMap<String, FeedEvent>>,
    secrets: Mutex<BTreeMap<String, String>>,
    wdata: Mutex<HashMap<(String, String), (u64, Value)>>,
    extra_defs: Vec<WidgetDef>,
    phones: Mutex<Vec<Value>>,
    wallpaper: Mutex<Option<Vec<u8>>>,
}

/// Shared handle to the mock agent state.
#[derive(Clone)]
pub struct Mock(Arc<Inner>);

impl Default for Mock {
    fn default() -> Self {
        Self::new(Config::default())
    }
}

impl Mock {
    pub fn new(config: Config) -> Self {
        Self::with_extra_defs(config, Vec::new())
    }

    /// Like [`Mock::new`], with extra catalogue entries served by `/api/widgets` (UI testing only:
    /// `PUT /api/config` still validates against the protocol catalogue).
    pub fn with_extra_defs(config: Config, extra_defs: Vec<WidgetDef>) -> Self {
        let (cfg_tx, _) = broadcast::channel(16);
        let (ev_tx, _) = broadcast::channel(64);
        Mock(Arc::new(Inner {
            config: Mutex::new(config),
            sim: Mutex::new(Sim::default()),
            pairing: Mutex::new(None),
            attempts: Mutex::new(0),
            cfg_tx,
            ev_tx,
            demo_n: Mutex::new(0),
            feeds: Mutex::new(HashMap::new()),
            secrets: Mutex::new(BTreeMap::new()),
            wdata: Mutex::new(HashMap::new()),
            extra_defs,
            phones: Mutex::new(seed_phones()),
            wallpaper: Mutex::new(None),
        }))
    }

    fn emit<T: serde::Serialize>(&self, name: &str, data: &T) {
        let _ = self
            .0
            .ev_tx
            .send((name.into(), serde_json::to_string(data).unwrap_or_default()));
    }

    /// Sample every active feed that is due (all of them when `force`), broadcasting changes.
    /// Only the `demo` provider exists in the mock.
    fn refresh_feeds(&self, force: bool) {
        let now = now_ms();
        let active = active_feed_ids(&self.config());
        let n = *self.0.demo_n.lock().unwrap();
        let mut fresh = Vec::new();
        {
            let mut feeds = self.0.feeds.lock().unwrap();
            feeds.retain(|id, _| active.contains(id));
            for id in &active {
                if split_feed_id(id).0 != "demo" {
                    continue;
                }
                let prev = feeds.get(id);
                let due = prev.is_none_or(|e| {
                    force || now.saturating_sub(e.t as u64) >= DEMO_INTERVAL_MS - 100
                });
                if !due {
                    continue;
                }
                let ev = FeedEvent {
                    id: id.clone(),
                    rev: prev.map_or(1, |e| e.rev + 1),
                    t: now as i64,
                    ok: true,
                    error: None,
                    data: json!({ "n": n, "t": now }),
                };
                feeds.insert(id.clone(), ev.clone());
                fresh.push(ev);
            }
        }
        for ev in fresh {
            self.emit("feed", &ev);
        }
    }

    fn cached_feeds(&self) -> Vec<FeedEvent> {
        let mut v: Vec<FeedEvent> = self.0.feeds.lock().unwrap().values().cloned().collect();
        v.sort_by(|a, b| a.id.cmp(&b.id));
        v
    }

    fn info(&self) -> Info {
        Info {
            protocol: rustbox_protocol::PROTOCOL_VERSION,
            version: env!("CARGO_PKG_VERSION").into(),
            os: "windows".into(),
            pc: PC_NAME.into(),
            config_rev: self.0.config.lock().unwrap().config_rev,
            usb_port: 8767,
            lan_port: 8766,
            update: None,
            phone_app: None,
        }
    }

    fn next_state(&self) -> State {
        let host = self.0.config.lock().unwrap().ping_host.clone();
        self.0.sim.lock().unwrap().next_state(&host)
    }

    /// Current config snapshot.
    pub fn config(&self) -> Config {
        self.0.config.lock().unwrap().clone()
    }
}

fn err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

async fn get_info(AxState(m): AxState<Mock>) -> Json<Info> {
    Json(m.info())
}

async fn get_config(AxState(m): AxState<Mock>) -> Json<Config> {
    Json(m.config())
}

async fn put_config(AxState(m): AxState<Mock>, body: axum::body::Bytes) -> Response {
    let mut cfg: Config = match serde_json::from_slice(&body) {
        Ok(c) => c,
        Err(e) => return err(StatusCode::BAD_REQUEST, format!("invalid JSON: {e}")),
    };
    if let Err(errs) = cfg.validate() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": errs.join("\n"), "errors": errs })),
        )
            .into_response();
    }
    {
        let mut cur = m.0.config.lock().unwrap();
        cfg.config_rev = cur.config_rev + 1;
        *cur = cfg.clone();
    }
    let _ = m.0.cfg_tx.send(cfg.clone());
    Json(cfg).into_response()
}

async fn get_templates() -> Json<Vec<rustbox_protocol::Template>> {
    Json(builtin_templates())
}

async fn get_widgets(AxState(m): AxState<Mock>) -> Json<Vec<WidgetDef>> {
    let mut defs = builtin_widget_defs();
    defs.extend(m.0.extra_defs.iter().cloned());
    Json(defs)
}

async fn get_state(AxState(m): AxState<Mock>) -> Json<State> {
    Json(m.next_state())
}

async fn get_feed(AxState(m): AxState<Mock>, Path(id): Path<String>) -> Response {
    m.refresh_feeds(false);
    match m.0.feeds.lock().unwrap().get(&id) {
        Some(e) => Json(e.clone()).into_response(),
        None => err(StatusCode::NOT_FOUND, format!("no feed '{id}'")),
    }
}

async fn get_feeds(AxState(m): AxState<Mock>) -> Json<Vec<FeedInfo>> {
    m.refresh_feeds(false);
    let feeds = m.0.feeds.lock().unwrap();
    let list = active_feed_ids(&m.config())
        .into_iter()
        .map(|id| {
            let provider = split_feed_id(&id).0.to_string();
            match feeds.get(&id) {
                Some(e) => FeedInfo {
                    interval_ms: DEMO_INTERVAL_MS,
                    last_t: Some(e.t),
                    ok: e.ok,
                    error: e.error.clone(),
                    id,
                    provider,
                },
                None => FeedInfo {
                    interval_ms: 0,
                    last_t: None,
                    ok: false,
                    error: Some(format!("no provider '{provider}' in the mock agent")),
                    id,
                    provider,
                },
            }
        })
        .collect();
    Json(list)
}

async fn post_action(AxState(m): AxState<Mock>, body: axum::body::Bytes) -> Response {
    let req: ActionRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => return err(StatusCode::BAD_REQUEST, format!("invalid JSON: {e}")),
    };
    let cfg = m.config();
    let Some(w) = cfg
        .pages
        .iter()
        .find(|p| p.id == req.page)
        .and_then(|p| p.widgets.iter().find(|w| w.id == req.widget))
    else {
        return err(
            StatusCode::BAD_REQUEST,
            format!(
                "unknown widget '{}/{}' (save the config first)",
                req.page, req.widget
            ),
        );
    };
    if !widget_def(&w.kind).is_some_and(|d| d.actions.contains(&req.action)) {
        return err(
            StatusCode::BAD_REQUEST,
            format!(
                "widget type '{}' does not declare action '{}'",
                w.kind, req.action
            ),
        );
    }
    if req.action != "demo.bump" {
        return err(
            StatusCode::NOT_FOUND,
            format!("no handler for action '{}' in the mock agent", req.action),
        );
    }
    let n = {
        let mut n = m.0.demo_n.lock().unwrap();
        *n += 1;
        *n
    };
    m.refresh_feeds(true);
    Json(ActionResponse {
        ok: true,
        data: Some(json!({ "n": n })),
        error: None,
    })
    .into_response()
}

async fn get_widget_data(
    AxState(m): AxState<Mock>,
    Path((page, widget)): Path<(String, String)>,
) -> Json<Value> {
    let data =
        m.0.wdata
            .lock()
            .unwrap()
            .get(&(page, widget))
            .map_or_else(|| json!({}), |(_, d)| d.clone());
    Json(data)
}

async fn put_widget_data(
    AxState(m): AxState<Mock>,
    Path((page, widget)): Path<(String, String)>,
    body: axum::body::Bytes,
) -> Response {
    if body.len() > MAX_WIDGET_DATA {
        return err(
            StatusCode::PAYLOAD_TOO_LARGE,
            "widget data is limited to 64 KiB",
        );
    }
    let data: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, format!("invalid JSON: {e}")),
    };
    let rev = {
        let mut map = m.0.wdata.lock().unwrap();
        let rev = map
            .get(&(page.clone(), widget.clone()))
            .map_or(1, |(r, _)| r + 1);
        map.insert((page.clone(), widget.clone()), (rev, data.clone()));
        rev
    };
    m.emit(
        "widget_data",
        &WidgetDataEvent {
            page,
            widget,
            rev,
            data,
        },
    );
    Json(json!({ "ok": true, "rev": rev })).into_response()
}

fn valid_secret_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 64
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

async fn get_secrets(AxState(m): AxState<Mock>) -> Json<SecretsList> {
    Json(SecretsList {
        keys: m.0.secrets.lock().unwrap().keys().cloned().collect(),
    })
}

async fn put_secret(AxState(m): AxState<Mock>, body: axum::body::Bytes) -> Response {
    let req: SecretPut = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(_) => return err(StatusCode::BAD_REQUEST, "invalid JSON body"),
    };
    if !valid_secret_name(&req.name) {
        return err(
            StatusCode::BAD_REQUEST,
            "secret name must be 1-64 characters of letters, digits, '_', '-' or '.'",
        );
    }
    let mut map = m.0.secrets.lock().unwrap();
    match req.value {
        Some(v) => map.insert(req.name, v),
        None => map.remove(&req.name),
    };
    Json(SecretsList {
        keys: map.keys().cloned().collect(),
    })
    .into_response()
}

/// Two fake phones so the editor's phone list can be developed without hardware.
fn seed_phones() -> Vec<Value> {
    let now = now_ms();
    vec![
        json!({"id": "a1b2c3d4e5f6", "name": "Flip 3", "via": "usb", "created": now - 86_400_000,
               "last_seen": now - 2_000, "online": true, "page": "home"}),
        json!({"id": "0f9e8d7c6b5a", "name": "Old Pixel", "via": "wifi", "created": now - 864_000_000,
               "last_seen": now - 7_200_000, "online": false, "page": ""}),
    ]
}

async fn list_phones(AxState(m): AxState<Mock>) -> Json<Value> {
    Json(json!({ "phones": *m.0.phones.lock().unwrap(), "now": now_ms() }))
}

async fn rename_phone(
    AxState(m): AxState<Mock>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    let name = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| {
            v["name"]
                .as_str()
                .map(|s| s.trim().chars().take(40).collect::<String>())
        })
        .unwrap_or_default();
    if name.is_empty() {
        return err(StatusCode::BAD_REQUEST, "the name must not be empty");
    }
    let mut list = m.0.phones.lock().unwrap();
    match list.iter_mut().find(|p| p["id"] == id) {
        Some(p) => p["name"] = json!(name),
        None => return err(StatusCode::NOT_FOUND, "no such phone"),
    }
    Json(json!({ "phones": *list })).into_response()
}

async fn revoke_phone(AxState(m): AxState<Mock>, Path(id): Path<String>) -> Response {
    let mut list = m.0.phones.lock().unwrap();
    let before = list.len();
    list.retain(|p| p["id"] != id);
    if list.len() == before {
        return err(StatusCode::NOT_FOUND, "no such phone");
    }
    Json(json!({ "phones": *list })).into_response()
}

async fn get_wallpaper(AxState(m): AxState<Mock>) -> Response {
    match m.0.wallpaper.lock().unwrap().clone() {
        Some(b) => {
            let ct = if b.starts_with(&[0x89, b'P']) {
                "image/png"
            } else {
                "image/jpeg"
            };
            ([(axum::http::header::CONTENT_TYPE, ct)], b).into_response()
        }
        None => err(StatusCode::NOT_FOUND, "no wallpaper"),
    }
}

async fn put_wallpaper(AxState(m): AxState<Mock>, body: axum::body::Bytes) -> Response {
    let ok = body.starts_with(&[0xff, 0xd8]) || body.starts_with(&[0x89, b'P', b'N', b'G']);
    if !ok {
        return err(StatusCode::BAD_REQUEST, "not a PNG or JPEG image");
    }
    let rev: String = body
        .iter()
        .take(4096)
        .fold(7u64, |a, b| a.wrapping_mul(31).wrapping_add(u64::from(*b)))
        .to_string();
    *m.0.wallpaper.lock().unwrap() = Some(body.to_vec());
    Json(json!({ "rev": rev, "bytes": body.len() })).into_response()
}

async fn delete_wallpaper(AxState(m): AxState<Mock>) -> Json<Value> {
    *m.0.wallpaper.lock().unwrap() = None;
    Json(json!({ "ok": true }))
}

async fn get_latency() -> Json<Value> {
    Json(json!({ "t": now_ms() }))
}

fn event<T: serde::Serialize>(name: &str, data: &T) -> Result<Event, Infallible> {
    Ok(Event::default()
        .event(name)
        .data(serde_json::to_string(data).unwrap_or_default()))
}

async fn stream_handler(
    AxState(m): AxState<Mock>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    m.refresh_feeds(false);
    let mut head = vec![event("hello", &m.info()), event("config", &m.config())];
    head.extend(m.cached_feeds().iter().map(|f| event("feed", f)));
    let m2 = m.clone();
    let stats = IntervalStream::new(tokio::time::interval(Duration::from_secs(1)))
        .map(move |_| event("stats", &m2.next_state()))
        .boxed();
    let cfgs = BroadcastStream::new(m.0.cfg_tx.subscribe())
        .filter_map(|r| async move { r.ok() })
        .map(|c| event("config", &c))
        .boxed();
    let evs = BroadcastStream::new(m.0.ev_tx.subscribe())
        .filter_map(|r| async move { r.ok() })
        .map(|(name, data)| Ok(Event::default().event(name).data(data)))
        .boxed();
    // Drives the demo provider; its output reaches clients through `evs`.
    let m3 = m.clone();
    let tick = IntervalStream::new(tokio::time::interval(Duration::from_secs(1)))
        .filter_map(move |_| {
            m3.refresh_feeds(false);
            async { None::<Result<Event, Infallible>> }
        })
        .boxed();
    let body = stream::iter(head).chain(stream::select_all(vec![stats, cfgs, evs, tick]));
    Sse::new(body).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

/// Deterministic fake QR-looking SVG derived from `seed` (not scannable).
fn fake_qr(seed: &str) -> String {
    let n = 25usize;
    let mut h: u64 = 1469598103934665603;
    for b in seed.bytes() {
        h = (h ^ b as u64).wrapping_mul(1099511628211);
    }
    let mut rects = String::new();
    for y in 0..n {
        for x in 0..n {
            h ^= h << 13;
            h ^= h >> 7;
            h ^= h << 17;
            let finder = |a: usize, b: usize| a < 7 && b < 7;
            let on = if finder(x, y) || finder(n - 1 - x, y) || finder(x, n - 1 - y) {
                let lx = if x < 7 { x } else { 6 - (x - (n - 7)) };
                let ly = if y < 7 { y } else { 6 - (y - (n - 7)) };
                let ring = lx == 0 || lx == 6 || ly == 0 || ly == 6;
                let core = (2..=4).contains(&lx) && (2..=4).contains(&ly);
                ring || core
            } else {
                h & 1 == 1
            };
            if on {
                rects.push_str(&format!(
                    "<rect x=\"{x}\" y=\"{y}\" width=\"1\" height=\"1\"/>"
                ));
            }
        }
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"-2 -2 {0} {0}\" shape-rendering=\"crispEdges\"><rect x=\"-2\" y=\"-2\" width=\"{0}\" height=\"{0}\" fill=\"#fff\"/><g fill=\"#000\">{1}</g></svg>",
        n + 4,
        rects
    )
}

async fn pair_start(AxState(m): AxState<Mock>) -> Response {
    if !m.0.config.lock().unwrap().lan.enabled {
        return err(
            StatusCode::CONFLICT,
            "Wi-Fi pairing is off: enable and save the LAN option first",
        );
    }
    let attempt = {
        let mut a = m.0.attempts.lock().unwrap();
        *a += 1;
        *a
    };
    let code = format!(
        "{:06}",
        (now_ms() / 7 + u64::from(attempt) * 7919) % 1_000_000
    );
    let fp = "ab12cd34ef56ab78";
    let start = PairStart {
        enabled: true,
        pc: PC_NAME.into(),
        hosts: vec!["192.168.1.20".into()],
        port: 8766,
        expires_at: now_ms() + PAIR_TTL_MS,
        attempt,
        check: check_string(fp),
        link: format!(
            "rustbox://pair?pc={PC_NAME}&fp={fp}&port=8766&hosts=192.168.1.20&code={code}"
        ),
        qr: fake_qr(&code),
        code,
    };
    *m.0.pairing.lock().unwrap() = Some(Pairing {
        start: start.clone(),
        cancelled: false,
    });
    Json(start).into_response()
}

async fn pair_cancel(AxState(m): AxState<Mock>, body: axum::body::Bytes) -> Response {
    let attempt = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| v["attempt"].as_u64());
    if let Some(p) = m.0.pairing.lock().unwrap().as_mut() {
        if attempt.is_none_or(|a| a == u64::from(p.start.attempt)) {
            p.cancelled = true;
        }
    }
    Json(json!({ "ok": true })).into_response()
}

/// Fake: a "phone" claims the code 6 s after it was issued.
async fn pair_status(AxState(m): AxState<Mock>) -> Json<Value> {
    let claims = match m.0.pairing.lock().unwrap().as_ref() {
        Some(p) if !p.cancelled => {
            let issued = p.start.expires_at.saturating_sub(PAIR_TTL_MS);
            u32::from(now_ms() >= issued + 6_000 && now_ms() < p.start.expires_at)
        }
        _ => 0,
    };
    Json(json!({ "claims": claims }))
}

/// Router with the mock agent API under `/api/*`.
pub fn api_router(mock: Mock) -> Router {
    Router::new()
        .route("/api/info", get(get_info))
        .route("/api/config", get(get_config).put(put_config))
        .route("/api/templates", get(get_templates))
        .route("/api/widgets", get(get_widgets))
        .route("/api/state", get(get_state))
        .route("/api/feed/{id}", get(get_feed))
        .route("/api/feeds", get(get_feeds))
        .route("/api/action", post(post_action))
        .route(
            "/api/widget-data/{page}/{widget}",
            get(get_widget_data).put(put_widget_data),
        )
        .route("/api/secrets", get(get_secrets).put(put_secret))
        .route("/api/latency", get(get_latency))
        .route("/api/phones", get(list_phones))
        .route(
            "/api/phones/{id}",
            axum::routing::put(rename_phone).delete(revoke_phone),
        )
        .route(
            "/api/wallpaper",
            get(get_wallpaper)
                .put(put_wallpaper)
                .delete(delete_wallpaper)
                .layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route("/api/stream", get(stream_handler))
        .route("/api/pair/start", post(pair_start))
        .route("/api/pair/cancel", post(pair_cancel))
        .route("/api/pair/status", get(pair_status))
        .with_state(mock)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    async fn call(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let b = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    fn put(cfg: &Value) -> Request<Body> {
        Request::put("/api/config")
            .header("content-type", "application/json")
            .body(Body::from(cfg.to_string()))
            .unwrap()
    }

    #[tokio::test]
    async fn catalogue_routes() {
        let app = api_router(Mock::default());
        let (s, v) = call(
            &app,
            Request::get("/api/templates").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(s, 200);
        assert!(v.as_array().unwrap().len() >= 4);
        let (s, v) = call(
            &app,
            Request::get("/api/widgets").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(s, 200);
        assert_eq!(v.as_array().unwrap().len(), builtin_widget_defs().len());
        assert!(v
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["type"] == "demo-counter"));
        let (s, v) = call(&app, Request::get("/api/info").body(Body::empty()).unwrap()).await;
        assert_eq!(s, 200);
        assert_eq!(v["pc"], PC_NAME);
        let (s, v) = call(
            &app,
            Request::get("/api/state").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(s, 200);
        assert_eq!(v["ev"], 1);
    }

    #[tokio::test]
    async fn put_config_validates_and_bumps_rev() {
        let app = api_router(Mock::default());
        let (_, mut cfg) = call(
            &app,
            Request::get("/api/config").body(Body::empty()).unwrap(),
        )
        .await;
        let rev = cfg["config_rev"].as_u64().unwrap();
        cfg["ping_host"] = json!("8.8.8.8");
        let (s, v) = call(&app, put(&cfg)).await;
        assert_eq!(s, 200);
        assert_eq!(v["config_rev"].as_u64().unwrap(), rev + 1);

        // overlapping widgets are rejected with every error listed
        cfg["pages"][0]["widgets"][1]["x"] = json!(0);
        cfg["pages"][0]["widgets"][1]["y"] = json!(0);
        let (s, v) = call(&app, put(&cfg)).await;
        assert_eq!(s, 400);
        assert!(v["error"].as_str().unwrap().contains("overlap"));
        assert!(!v["errors"].as_array().unwrap().is_empty());
        let (_, now) = call(
            &app,
            Request::get("/api/config").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(now["config_rev"].as_u64().unwrap(), rev + 1);

        let bad = Request::put("/api/config")
            .body(Body::from("{nope"))
            .unwrap();
        assert_eq!(call(&app, bad).await.0, 400);
    }

    #[tokio::test]
    async fn pairing_requires_lan_then_works() {
        let app = api_router(Mock::default());
        let post_start = || {
            Request::post("/api/pair/start")
                .body(Body::empty())
                .unwrap()
        };
        assert_eq!(call(&app, post_start()).await.0, 409);
        let (_, mut cfg) = call(
            &app,
            Request::get("/api/config").body(Body::empty()).unwrap(),
        )
        .await;
        cfg["lan"]["enabled"] = json!(true);
        assert_eq!(call(&app, put(&cfg)).await.0, 200);
        let (s, v) = call(&app, post_start()).await;
        assert_eq!(s, 200);
        assert_eq!(v["code"].as_str().unwrap().len(), 6);
        assert_eq!(v["check"], "AB-12-CD");
        assert!(v["qr"].as_str().unwrap().starts_with("<svg"));
        let (s, v) = call(
            &app,
            Request::get("/api/pair/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!((s, v["claims"].as_u64()), (StatusCode::OK, Some(0)));
    }

    #[test]
    fn sim_stays_in_range_and_increments() {
        let mut sim = Sim::default();
        let mut last = 0;
        for _ in 0..500 {
            let s = sim.next_state("h");
            assert!(s.ev > last);
            last = s.ev;
            assert!((0.0..=100.0).contains(&s.cpu.total));
            assert!((0.0..=100.0).contains(&s.ram.percent));
            assert!(s.net.down_bps >= 0.0);
        }
    }

    #[tokio::test]
    async fn stream_starts_with_hello_and_config() {
        use tokio::io::AsyncReadExt;
        let app = Router::new()
            .merge(crate::router())
            .merge(api_router(Mock::default()));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let srv = tokio::spawn(async move { axum::serve(l, app).await });
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        tokio::io::AsyncWriteExt::write_all(
            &mut s,
            b"GET /api/stream HTTP/1.1\r\nHost: x\r\nAccept: text/event-stream\r\n\r\n",
        )
        .await
        .unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let text = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let n = s.read(&mut chunk).await.unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let t = String::from_utf8_lossy(&buf).to_string();
                if t.contains("event: stats") || n == 0 {
                    return t;
                }
            }
        })
        .await
        .unwrap();
        srv.abort();
        let hello = text.find("event: hello").unwrap();
        let cfg = text.find("event: config").unwrap();
        assert!(hello < cfg);
        assert!(text.contains("text/event-stream"));
        assert!(text.contains("event: stats"));
    }

    fn req(method: &str, uri: &str, body: Option<Value>) -> Request<Body> {
        let b = Request::builder().method(method).uri(uri);
        match body {
            Some(v) => b
                .header("content-type", "application/json")
                .body(Body::from(v.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        }
    }

    /// Mock with a saved config holding a demo-counter widget `w9` on page `home`.
    async fn app_with_demo() -> Router {
        let app = api_router(Mock::default());
        let (_, mut cfg) = call(&app, req("GET", "/api/config", None)).await;
        cfg["pages"][0]["widgets"] = json!([
            {"id": "w9", "type": "demo-counter", "x": 0, "y": 0, "w": 3, "h": 2, "options": {}}
        ]);
        assert_eq!(call(&app, put(&cfg)).await.0, 200);
        app
    }

    #[tokio::test]
    async fn info_declares_protocol_2_and_catalogue_has_v2_fields() {
        let app = api_router(Mock::default());
        let (_, v) = call(&app, req("GET", "/api/info", None)).await;
        assert_eq!(v["protocol"], 2);
        let (_, v) = call(&app, req("GET", "/api/widgets", None)).await;
        let d = v
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["type"] == "demo-counter")
            .unwrap();
        assert_eq!(d["hidden"], true);
        assert_eq!(d["actions"], json!(["demo.bump"]));
        assert_eq!(d["feeds"], json!(["demo"]));
    }

    #[tokio::test]
    async fn feeds_demo_and_actions() {
        let app = app_with_demo().await;
        let (s, f) = call(&app, req("GET", "/api/feed/demo", None)).await;
        assert_eq!(s, 200);
        assert_eq!(f["id"], "demo");
        assert_eq!(f["data"]["n"], 0);
        assert_eq!(f["ok"], true);
        let (s, list) = call(&app, req("GET", "/api/feeds", None)).await;
        assert_eq!(s, 200);
        assert_eq!(list[0]["id"], "demo");
        assert_eq!(list[0]["provider"], "demo");
        assert_eq!(list[0]["ok"], true);
        assert_eq!(call(&app, req("GET", "/api/feed/nope", None)).await.0, 404);

        let bump = |action: &str, widget: &str| {
            req(
                "POST",
                "/api/action",
                Some(json!({"page": "home", "widget": widget, "action": action, "args": {}})),
            )
        };
        let (s, r) = call(&app, bump("demo.bump", "w9")).await;
        assert_eq!(
            (s, r["ok"].clone(), r["data"]["n"].clone()),
            (StatusCode::OK, json!(true), json!(1))
        );
        let (_, f2) = call(&app, req("GET", "/api/feed/demo", None)).await;
        assert_eq!(f2["data"]["n"], 1);
        assert!(f2["rev"].as_u64() > f["rev"].as_u64());
        // undeclared action / unknown widget are 400
        assert_eq!(call(&app, bump("x.y", "w9")).await.0, 400);
        assert_eq!(call(&app, bump("demo.bump", "nope")).await.0, 400);
    }

    #[tokio::test]
    async fn feeds_without_active_widgets_are_empty() {
        let app = api_router(Mock::default());
        let (_, list) = call(&app, req("GET", "/api/feeds", None)).await;
        // The default config's tiles have feeds of their own, but nothing uses `demo`.
        assert!(list.as_array().unwrap().iter().all(|f| f["id"] != "demo"));
        assert_eq!(call(&app, req("GET", "/api/feed/demo", None)).await.0, 404);
    }

    #[tokio::test]
    async fn widget_data_round_trip_and_limit() {
        let app = api_router(Mock::default());
        let url = "/api/widget-data/home/w1";
        assert_eq!(
            call(&app, req("GET", url, None)).await,
            (StatusCode::OK, json!({}))
        );
        let (s, r) = call(&app, req("PUT", url, Some(json!({"items": ["a"]})))).await;
        assert_eq!((s, r["rev"].clone()), (StatusCode::OK, json!(1)));
        assert_eq!(
            call(&app, req("GET", url, None)).await.1,
            json!({"items": ["a"]})
        );
        let (_, r) = call(&app, req("PUT", url, Some(json!({"items": []})))).await;
        assert_eq!(r["rev"], 2);
        let big = json!({"blob": "x".repeat(MAX_WIDGET_DATA)});
        assert_eq!(call(&app, req("PUT", url, Some(big))).await.0, 413);
        let bad = Request::put(url).body(Body::from("{nope")).unwrap();
        assert_eq!(call(&app, bad).await.0, 400);
    }

    #[tokio::test]
    async fn secrets_store_names_only() {
        let app = api_router(Mock::default());
        assert_eq!(
            call(&app, req("GET", "/api/secrets", None)).await.1,
            json!({"keys": []})
        );
        let put_secret = |name: &str, value: Value| {
            req(
                "PUT",
                "/api/secrets",
                Some(json!({"name": name, "value": value})),
            )
        };
        let (s, v) = call(&app, put_secret("slack_token", json!("xoxb-very-secret"))).await;
        assert_eq!(
            (s, v.clone()),
            (StatusCode::OK, json!({"keys": ["slack_token"]}))
        );
        let (_, v) = call(&app, req("GET", "/api/secrets", None)).await;
        assert_eq!(v, json!({"keys": ["slack_token"]}));
        assert!(!v.to_string().contains("xoxb"));
        assert_eq!(call(&app, put_secret("bad name!", json!("v"))).await.0, 400);
        let (_, v) = call(&app, put_secret("slack_token", Value::Null)).await;
        assert_eq!(v, json!({"keys": []}));
    }

    #[tokio::test]
    async fn stream_replays_feed_and_pushes_widget_data() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let app = app_with_demo().await;
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let srv = tokio::spawn(async move { axum::serve(l, app).await });
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(b"GET /api/stream HTTP/1.1\r\nHost: x\r\nAccept: text/event-stream\r\n\r\n")
            .await
            .unwrap();
        let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
        let body = r#"{"a":1}"#;
        c.write_all(
            format!(
                "PUT /api/widget-data/home/w9 HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let text = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let n = s.read(&mut chunk).await.unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let t = String::from_utf8_lossy(&buf).to_string();
                if t.contains("event: widget_data") || n == 0 {
                    return t;
                }
            }
        })
        .await
        .unwrap();
        srv.abort();
        let (cfg, feed) = (
            text.find("event: config").unwrap(),
            text.find("event: feed").unwrap(),
        );
        assert!(cfg < feed, "cached feed follows config");
        assert!(text.contains("event: widget_data") && text.contains(r#""widget":"w9""#));
    }
}
