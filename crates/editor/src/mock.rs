//! In-memory mock of the agent API, for developing and testing the editor without the agent.
//!
//! Mirrors the local-listener routes of `docs/PROTOCOL.md`: info, config (GET/PUT with
//! `Config::validate`), templates, widgets, state, SSE stream, latency and fake pairing.

use std::{
    convert::Infallible,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    extract::State as AxState,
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
    builtin_templates, builtin_widget_defs, check_string, Config, Cpu, Disk, Info, Net, NetIface,
    PairStart, Ping, Ram, State,
};
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_stream::wrappers::{BroadcastStream, IntervalStream};

const PC_NAME: &str = "MOCK-PC";
const PAIR_TTL_MS: u64 = 120_000;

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
        let (cfg_tx, _) = broadcast::channel(16);
        Mock(Arc::new(Inner {
            config: Mutex::new(config),
            sim: Mutex::new(Sim::default()),
            pairing: Mutex::new(None),
            attempts: Mutex::new(0),
            cfg_tx,
        }))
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

async fn get_widgets() -> Json<Vec<rustbox_protocol::WidgetDef>> {
    Json(builtin_widget_defs())
}

async fn get_state(AxState(m): AxState<Mock>) -> Json<State> {
    Json(m.next_state())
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
    let head = stream::iter(vec![
        event("hello", &m.info()),
        event("config", &m.config()),
    ]);
    let m2 = m.clone();
    let stats = IntervalStream::new(tokio::time::interval(Duration::from_secs(1)))
        .map(move |_| event("stats", &m2.next_state()));
    let cfgs = BroadcastStream::new(m.0.cfg_tx.subscribe())
        .filter_map(|r| async move { r.ok() })
        .map(|c| event("config", &c));
    let body = head.chain(stream::select(stats, cfgs));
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
        .route("/api/latency", get(get_latency))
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
        assert_eq!(v.as_array().unwrap().len(), 8);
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
}
