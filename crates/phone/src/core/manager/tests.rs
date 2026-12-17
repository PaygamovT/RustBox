//! Manager tests against a fake in-process agent (plain TCP and TLS).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustbox_protocol::{Config, Info, PairClaimResponse, PairData, SseEvent, State};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use super::*;
use crate::core::storage::MemStorage;
use crate::core::tls::fingerprint_hex;

const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[derive(Debug, Clone)]
struct Req {
    method: String,
    path: String,
    key: Option<String>,
    at: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    /// hello + config + stats every 20 ms.
    Normal,
    /// hello + config + one stats, then silence (stall).
    Silent,
    /// hello + config + one stats, then close.
    CloseAfterHello,
    /// Read the request, then drop the connection.
    Down,
}

struct AgentState {
    key: Mutex<String>,
    mode: Mutex<Mode>,
    reqs: Mutex<Vec<Req>>,
    pair: PairData,
    wrong_codes: AtomicUsize,
    extra_events: Mutex<Vec<String>>,
}

impl AgentState {
    fn count(&self, path: &str) -> usize {
        self.reqs
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.path == path)
            .count()
    }
    fn set_mode(&self, m: Mode) {
        *self.mode.lock().unwrap() = m;
    }
}

struct FakeAgent {
    port: u16,
    st: Arc<AgentState>,
    cert_fp: String,
}

fn chunk(s: &str) -> Vec<u8> {
    format!("{:x}\r\n{}\r\n", s.len(), s).into_bytes()
}

async fn read_request<S: AsyncRead + Unpin>(s: &mut S) -> Option<(Req, String)> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        let n = s.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split_whitespace();
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let mut key = None;
    let mut len = 0usize;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "x-rustbox-key" => key = Some(v.trim().to_string()),
                "content-length" => len = v.trim().parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    let mut body = buf[end + 4..].to_vec();
    while body.len() < len {
        let n = s.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    Some((
        Req {
            method,
            path,
            key,
            at: Instant::now(),
        },
        String::from_utf8_lossy(&body).into_owned(),
    ))
}

async fn respond<S: AsyncWrite + Unpin>(s: &mut S, status: &str, body: &str) {
    let r = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let _ = s.write_all(r.as_bytes()).await;
}

fn info() -> Info {
    Info {
        version: "0.1.0".into(),
        pc: "FAKE-PC".into(),
        ..Info::default()
    }
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(mut s: S, st: Arc<AgentState>) {
    let Some((req, body)) = read_request(&mut s).await else {
        return;
    };
    st.reqs.lock().unwrap().push(req.clone());
    if *st.mode.lock().unwrap() == Mode::Down {
        return;
    }
    let want = st.key.lock().unwrap().clone();
    let authed = req.key.as_deref() == Some(want.as_str());
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/pair") => {
            let mut p = st.pair.clone();
            p.key = want;
            respond(&mut s, "200 OK", &serde_json::to_string(&p).unwrap()).await;
        }
        ("POST", "/api/pair/claim") => {
            let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            if v["code"] == "123456" && v["device"] == "Test Phone" {
                let r = PairClaimResponse {
                    key: want,
                    name: "FAKE-PC".into(),
                };
                respond(&mut s, "200 OK", &serde_json::to_string(&r).unwrap()).await;
            } else {
                st.wrong_codes.fetch_add(1, Ordering::SeqCst);
                respond(&mut s, "403 Forbidden", r#"{"error":"bad code"}"#).await;
            }
        }
        _ if !authed => respond(&mut s, "401 Unauthorized", r#"{"error":"key"}"#).await,
        ("GET", "/api/state") => {
            let polls = st.count("/api/state") as u64;
            let state = State {
                ev: polls,
                uptime_s: 7,
                ..State::default()
            };
            respond(&mut s, "200 OK", &serde_json::to_string(&state).unwrap()).await;
        }
        ("GET", "/api/config") => {
            respond(
                &mut s,
                "200 OK",
                &serde_json::to_string(&Config::default()).unwrap(),
            )
            .await;
        }
        ("GET", "/api/stream") => {
            let _ = s
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n",
                )
                .await;
            let mode = *st.mode.lock().unwrap();
            let mut first = SseEvent::Hello(info()).to_sse_string();
            first += &SseEvent::Config(Config::default()).to_sse_string();
            for e in st.extra_events.lock().unwrap().iter() {
                first += e;
            }
            let stats = |ev: u64| {
                SseEvent::Stats(State {
                    ev,
                    ..State::default()
                })
                .to_sse_string()
            };
            first += &stats(1);
            if s.write_all(&chunk(&first)).await.is_err() {
                return;
            }
            match mode {
                Mode::Normal => {
                    let mut ev = 2;
                    loop {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        if s.write_all(&chunk(&stats(ev))).await.is_err() {
                            return;
                        }
                        ev += 1;
                    }
                }
                Mode::Silent => tokio::time::sleep(Duration::from_secs(30)).await,
                Mode::CloseAfterHello | Mode::Down => {}
            }
        }
        _ => respond(&mut s, "404 Not Found", r#"{"error":"nope"}"#).await,
    }
}

async fn start_agent(mode: Mode, tls: bool) -> FakeAgent {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let st = Arc::new(AgentState {
        key: Mutex::new(KEY.into()),
        mode: Mutex::new(mode),
        reqs: Mutex::new(Vec::new()),
        pair: PairData {
            pc: "FAKE-PC".into(),
            hosts: vec!["127.0.0.1".into()],
            port: 1,
            fingerprint: String::new(),
            key: KEY.into(),
        },
        wrong_codes: AtomicUsize::new(0),
        extra_events: Mutex::new(Vec::new()),
    });
    let mut cert_fp = String::new();
    let mut acceptor = None;
    if tls {
        let ck = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string()]).unwrap();
        let der: CertificateDer<'static> = ck.cert.der().clone();
        cert_fp = fingerprint_hex(der.as_ref());
        let key = PrivatePkcs8KeyDer::from(ck.key_pair.serialize_der());
        let cfg = rustls::ServerConfig::builder_with_provider(crate::core::tls::provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![der], key.into())
            .unwrap();
        acceptor = Some(TlsAcceptor::from(Arc::new(cfg)));
    }
    let st2 = st.clone();
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                return;
            };
            let st = st2.clone();
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                match acceptor {
                    Some(a) => {
                        if let Ok(tls) = a.accept(tcp).await {
                            serve(tls, st).await;
                        }
                    }
                    None => serve(tcp, st).await,
                }
            });
        }
    });
    FakeAgent { port, st, cert_fp }
}

fn fast() -> Timings {
    Timings {
        connect: Duration::from_secs(2),
        request: Duration::from_secs(2),
        stall: Duration::from_millis(300),
        poll: Duration::from_millis(40),
        feed_grace: Duration::from_millis(30),
        backoff_base: Duration::from_millis(50),
        backoff_max: Duration::from_millis(200),
    }
}

fn cfg(port: u16) -> ManagerConfig {
    ManagerConfig {
        plain_host: "127.0.0.1".into(),
        plain_port: port,
        device_name: "Test Phone".into(),
        timings: fast(),
    }
}

fn creds(wifi_port: u16, fp: &str) -> PairData {
    PairData {
        pc: "FAKE-PC".into(),
        hosts: vec!["127.0.0.1".into()],
        port: wifi_port,
        fingerprint: fp.into(),
        key: KEY.into(),
    }
}

async fn closed_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    l.local_addr().unwrap().port()
}

async fn wait_for(h: &Handle, what: &str, pred: impl Fn(&Snapshot) -> bool) -> Snapshot {
    let start = Instant::now();
    loop {
        let s = h.snapshot();
        if pred(&s) {
            return s;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}; last snapshot: {s:?}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn stream_events_over_usb_with_key_header() {
    let agent = start_agent(Mode::Normal, false).await;
    let store = Arc::new(MemStorage::new(Some(creds(1, ""))));
    let h = spawn(store, cfg(agent.port));
    let s = wait_for(&h, "stats", |s| {
        s.streaming && s.state.as_ref().is_some_and(|st| st.ev >= 3) && s.config.is_some()
    })
    .await;
    assert_eq!(s.conn, ConnState::Usb);
    assert_eq!(s.info.unwrap().pc, "FAKE-PC");
    assert!(s.paired);
    let reqs = agent.st.reqs.lock().unwrap().clone();
    let stream = reqs.iter().find(|r| r.path == "/api/stream").unwrap();
    assert_eq!(stream.method, "GET");
    assert_eq!(stream.key.as_deref(), Some(KEY));
}

#[tokio::test]
async fn page_event_bumps_sequence() {
    let agent = start_agent(Mode::Normal, false).await;
    agent
        .st
        .extra_events
        .lock()
        .unwrap()
        .push("event: page\ndata: {\"page\":\"p2\"}\n\n".into());
    let h = spawn(
        Arc::new(MemStorage::new(Some(creds(1, "")))),
        cfg(agent.port),
    );
    let s = wait_for(&h, "page request", |s| s.page_request.is_some()).await;
    assert_eq!(
        s.page_request,
        Some(PageRequest {
            seq: 1,
            page: "p2".into()
        })
    );
}

#[tokio::test]
async fn stall_is_a_drop_then_polls_then_reconnects() {
    let agent = start_agent(Mode::Silent, false).await;
    let h = spawn(
        Arc::new(MemStorage::new(Some(creds(1, "")))),
        cfg(agent.port),
    );
    wait_for(&h, "stream up", |s| s.streaming).await;
    let up = Instant::now();
    // Silence longer than `stall` must drop the stream...
    wait_for(&h, "stream dropped", |s| !s.streaming).await;
    assert!(
        up.elapsed() >= Duration::from_millis(250),
        "dropped too early"
    );
    // ...and polling GET /api/state keeps the data fresh.
    wait_for(&h, "polled state", |s| {
        !s.streaming
            && s.conn == ConnState::Usb
            && s.state.as_ref().is_some_and(|st| st.uptime_s == 7)
    })
    .await;
    assert!(agent.st.count("/api/state") >= 1);
    // Agent recovers: the manager must stream again.
    agent.st.set_mode(Mode::Normal);
    wait_for(&h, "stream restored", |s| s.streaming).await;
    assert!(agent.st.count("/api/stream") >= 2);
}

#[tokio::test]
async fn closed_stream_triggers_reconnect() {
    let agent = start_agent(Mode::CloseAfterHello, false).await;
    let h = spawn(
        Arc::new(MemStorage::new(Some(creds(1, "")))),
        cfg(agent.port),
    );
    wait_for(&h, "second stream request", |_| {
        agent.st.count("/api/stream") >= 3
    })
    .await;
    drop(h);
}

#[tokio::test]
async fn backoff_grows_and_caps_while_offline() {
    let agent = start_agent(Mode::Down, false).await;
    let h = spawn(
        Arc::new(MemStorage::new(Some(creds(1, "")))),
        cfg(agent.port),
    );
    wait_for(&h, "5 stream attempts", |_| {
        agent.st.count("/api/stream") >= 5
    })
    .await;
    let snap = h.snapshot();
    assert_eq!(snap.conn, ConnState::Offline);
    assert!(!snap.streaming);
    let times: Vec<Instant> = agent
        .st
        .reqs
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.path == "/api/stream")
        .map(|r| r.at)
        .collect();
    let gaps: Vec<u128> = times
        .windows(2)
        .map(|w| (w[1] - w[0]).as_millis())
        .collect();
    // Delays are 50, 100, 200, 200 ms (plus poll/connect overhead).
    assert!(gaps[0] >= 45 && gaps[0] < 200, "gaps {gaps:?}");
    assert!(gaps[1] >= 95, "gaps {gaps:?}");
    assert!(gaps[2] >= 190, "gaps {gaps:?}");
    assert!(gaps[3] >= 190 && gaps[3] < 500, "gaps {gaps:?}");
    // And while down it polled /api/state.
    assert!(agent.st.count("/api/state") >= 3);
}

#[tokio::test]
async fn first_run_fetches_pair_data_over_usb() {
    let agent = start_agent(Mode::Normal, false).await;
    let store = Arc::new(MemStorage::default());
    let h = spawn(store.clone(), cfg(agent.port));
    let s = wait_for(&h, "stream after pairing", |s| s.streaming).await;
    assert!(s.paired);
    assert_eq!(s.pc, "FAKE-PC");
    assert_eq!(store.load().unwrap().key, KEY);
    let reqs = agent.st.reqs.lock().unwrap().clone();
    assert_eq!(reqs[0].path, "/api/pair");
    assert_eq!(reqs[0].key, None);
}

#[tokio::test]
async fn rejected_key_is_replaced_via_usb() {
    let agent = start_agent(Mode::Normal, false).await;
    let mut stale = creds(1, "");
    stale.key = "stale".into();
    let store = Arc::new(MemStorage::new(Some(stale)));
    let h = spawn(store.clone(), cfg(agent.port));
    wait_for(&h, "stream with fresh key", |s| s.streaming).await;
    assert_eq!(store.load().unwrap().key, KEY);
    let reqs = agent.st.reqs.lock().unwrap().clone();
    assert_eq!(reqs[0].key.as_deref(), Some("stale"));
}

#[tokio::test]
async fn wifi_stream_with_pinned_certificate() {
    let agent = start_agent(Mode::Normal, true).await;
    let dead_usb = closed_port().await;
    let store = Arc::new(MemStorage::new(Some(creds(agent.port, &agent.cert_fp))));
    let h = spawn(store, cfg(dead_usb));
    let s = wait_for(&h, "wifi stream", |s| s.streaming).await;
    assert_eq!(s.conn, ConnState::Wifi);
    let reqs = agent.st.reqs.lock().unwrap().clone();
    assert!(reqs
        .iter()
        .any(|r| r.path == "/api/stream" && r.key.as_deref() == Some(KEY)));
}

#[tokio::test]
async fn wifi_with_wrong_fingerprint_is_refused() {
    let agent = start_agent(Mode::Normal, true).await;
    let dead_usb = closed_port().await;
    let wrong = "00".repeat(32);
    let h = spawn(
        Arc::new(MemStorage::new(Some(creds(agent.port, &wrong)))),
        cfg(dead_usb),
    );
    tokio::time::sleep(Duration::from_millis(600)).await;
    let s = wait_for(&h, "offline", |s| s.conn == ConnState::Offline).await;
    assert!(!s.streaming && s.state.is_none());
    assert_eq!(
        agent.st.count("/api/stream"),
        0,
        "key must never reach an unpinned server"
    );
}

#[tokio::test]
async fn pairing_by_code_pins_and_stores() {
    let agent = start_agent(Mode::Normal, true).await;
    let dead_usb = closed_port().await;
    let store = Arc::new(MemStorage::default());
    let h = spawn(store.clone(), cfg(dead_usb));
    h.claim(ClaimRequest {
        hosts: vec!["127.0.0.1".into()],
        port: agent.port,
        code: "123456".into(),
        fingerprint: Some(agent.cert_fp.to_uppercase()),
    });
    let s = wait_for(&h, "pair done", |s| {
        matches!(s.pair, PairProgress::Done { .. })
    })
    .await;
    let PairProgress::Done { pc, check } = s.pair else {
        unreachable!()
    };
    assert_eq!(pc, "FAKE-PC");
    assert_eq!(check, rustbox_protocol::check_string(&agent.cert_fp));
    let saved = store.load().unwrap();
    assert_eq!(saved.key, KEY);
    assert_eq!(saved.fingerprint, agent.cert_fp);
    assert_eq!(saved.port, agent.port);
    // After pairing the manager connects over Wi-Fi by itself.
    wait_for(&h, "wifi stream after pairing", |s| {
        s.streaming && s.conn == ConnState::Wifi
    })
    .await;
}

#[tokio::test]
async fn pairing_trust_on_first_use_reports_check_string() {
    let agent = start_agent(Mode::Normal, true).await;
    let store = Arc::new(MemStorage::default());
    let h = spawn(store.clone(), cfg(closed_port().await));
    h.claim(ClaimRequest {
        hosts: vec!["127.0.0.1".into()],
        port: agent.port,
        code: "123456".into(),
        fingerprint: None,
    });
    wait_for(&h, "pair done", |s| {
        matches!(s.pair, PairProgress::Done { .. })
    })
    .await;
    assert_eq!(store.load().unwrap().fingerprint, agent.cert_fp);
}

#[tokio::test]
async fn pairing_failures() {
    let agent = start_agent(Mode::Normal, true).await;
    let store = Arc::new(MemStorage::default());
    let h = spawn(store.clone(), cfg(closed_port().await));
    // Wrong code.
    h.claim(ClaimRequest {
        hosts: vec!["127.0.0.1".into()],
        port: agent.port,
        code: "000000".into(),
        fingerprint: Some(agent.cert_fp.clone()),
    });
    let s = wait_for(&h, "failure", |s| matches!(s.pair, PairProgress::Failed(_))).await;
    assert!(matches!(&s.pair, PairProgress::Failed(m) if m.contains("403")));
    assert_eq!(agent.st.wrong_codes.load(Ordering::SeqCst), 1);
    assert!(store.load().is_none());
    // Wrong fingerprint: the code must not even be sent.
    h.claim(ClaimRequest {
        hosts: vec!["127.0.0.1".into()],
        port: agent.port,
        code: "123456".into(),
        fingerprint: Some("11".repeat(32)),
    });
    wait_for(&h, "working", |s| {
        s.pair == PairProgress::Working || matches!(s.pair, PairProgress::Failed(_))
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(store.load().is_none());
    assert_eq!(agent.st.count("/api/pair/claim"), 1);
}

#[tokio::test]
async fn forget_clears_credentials() {
    let agent = start_agent(Mode::Down, false).await;
    let store = Arc::new(MemStorage::new(Some(creds(1, ""))));
    let h = spawn(store.clone(), cfg(agent.port));
    wait_for(&h, "paired", |s| s.paired).await;
    h.forget();
    wait_for(&h, "unpaired", |s| !s.paired).await;
    assert!(store.load().is_none());
}

#[test]
fn utf8_tail_is_kept() {
    let euro = "\u{20ac}".as_bytes().to_vec();
    let mut buf = b"a".to_vec();
    buf.extend_from_slice(&euro[..2]);
    assert_eq!(take_utf8(&mut buf), "a");
    buf.extend_from_slice(&euro[2..]);
    assert_eq!(take_utf8(&mut buf), "\u{20ac}");
    assert!(buf.is_empty());
}
