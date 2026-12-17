//! `SimPhone`: requests, pairing and the self-healing SSE stream.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustbox_protocol::{
    Config, Info, PairClaimRequest, PairClaimResponse, PairData, SseEvent, SseParser, State,
};
use serde::Serialize;
use tokio::io::AsyncReadExt;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

use crate::http::{self, BoxIo, ChunkDecoder, HttpResponse};
use crate::{ConnState, Error, SimConfig, Target};

/// One thing the phone observed.
#[derive(Debug, Clone)]
pub enum Record {
    /// Stream established (HTTP 200 head received).
    Connected,
    /// A parsed SSE event.
    Event(SseEvent),
    /// An SSE message that could not be parsed (name, error).
    BadEvent(String, String),
    /// A new `State` obtained by polling while the stream was down.
    Polled(State),
    /// The stream ended (EOF, error or stall); the reason.
    Dropped(String),
    /// A (re)connect attempt failed.
    ConnectFailed(String),
    /// A polling request failed.
    PollFailed(String),
}

#[derive(Debug, Clone)]
pub struct Recorded {
    pub at: Instant,
    pub rec: Record,
}

struct Inner {
    target: Target,
    cfg: SimConfig,
    key: Mutex<Option<String>>,
    log: Mutex<Vec<Recorded>>,
    state_tx: watch::Sender<ConnState>,
    streaming: AtomicBool,
}

impl Inner {
    fn record(&self, rec: Record) {
        self.log.lock().unwrap().push(Recorded {
            at: Instant::now(),
            rec,
        });
    }

    fn key(&self) -> Option<String> {
        self.key.lock().unwrap().clone()
    }

    fn set_state(&self, s: ConnState) {
        self.state_tx.send_replace(s);
    }
}

/// A simulated phone. Cheap to clone; clones share the key, the log and the state.
#[derive(Clone)]
pub struct SimPhone {
    inner: Arc<Inner>,
}

/// Handle to a running stream supervisor. Dropping it stops the stream.
pub struct EventStream {
    rx: mpsc::UnboundedReceiver<SseEvent>,
    task: JoinHandle<()>,
    inner: Arc<Inner>,
}

impl EventStream {
    /// Next SSE event (across reconnects), or `None` once stopped.
    pub async fn next(&mut self) -> Option<SseEvent> {
        self.rx.recv().await
    }

    /// Next event within `dur`; `None` on timeout.
    pub async fn next_timeout(&mut self, dur: Duration) -> Option<SseEvent> {
        timeout(dur, self.rx.recv()).await.ok().flatten()
    }

    /// Collect events until `pred` accepts one or `dur` elapses; returns everything seen.
    pub async fn collect_until(
        &mut self,
        dur: Duration,
        mut pred: impl FnMut(&[SseEvent]) -> bool,
    ) -> Vec<SseEvent> {
        let end = tokio::time::Instant::now() + dur;
        let mut out = Vec::new();
        while let Ok(Some(e)) = tokio::time::timeout_at(end, self.rx.recv()).await {
            out.push(e);
            if pred(&out) {
                break;
            }
        }
        out
    }

    /// Stop the supervisor.
    pub fn stop(self) {}
}

impl Drop for EventStream {
    fn drop(&mut self) {
        self.task.abort();
        self.inner.streaming.store(false, Ordering::SeqCst);
    }
}

impl SimPhone {
    /// Phone on the USB tunnel (or the Local listener): plain HTTP.
    pub fn usb(addr: std::net::SocketAddr) -> Self {
        Self::new(Target::Plain(addr), SimConfig::default())
    }

    /// Phone on Wi-Fi: HTTPS pinned to `fingerprint`.
    pub fn wifi(addr: std::net::SocketAddr, fingerprint: &str) -> Self {
        Self::new(
            Target::Pinned {
                addr,
                fingerprint: fingerprint.to_string(),
            },
            SimConfig::default(),
        )
    }

    pub fn new(target: Target, cfg: SimConfig) -> Self {
        let (state_tx, _) = watch::channel(ConnState::Connecting);
        SimPhone {
            inner: Arc::new(Inner {
                target,
                cfg,
                key: Mutex::new(None),
                log: Mutex::new(Vec::new()),
                state_tx,
                streaming: AtomicBool::new(false),
            }),
        }
    }

    /// A phone with different timings, same target and key.
    pub fn with_config(self, cfg: SimConfig) -> Self {
        let key = self.inner.key();
        let p = SimPhone::new(self.inner.target.clone(), cfg);
        *p.inner.key.lock().unwrap() = key;
        p
    }

    pub fn target(&self) -> &Target {
        &self.inner.target
    }

    pub fn config(&self) -> &SimConfig {
        &self.inner.cfg
    }

    pub fn key(&self) -> Option<String> {
        self.inner.key()
    }

    pub fn set_key(&self, key: Option<String>) {
        *self.inner.key.lock().unwrap() = key;
    }

    // ---- plain requests -------------------------------------------------------------------

    /// Raw request with the stored key (if any). Never fails on HTTP status.
    pub async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<HttpResponse, Error> {
        let key = self.inner.key();
        self.request_with_key(method, path, key.as_deref(), body)
            .await
    }

    /// Raw request with an explicit key (or none).
    pub async fn request_with_key(
        &self,
        method: &str,
        path: &str,
        key: Option<&str>,
        body: Option<&[u8]>,
    ) -> Result<HttpResponse, Error> {
        http::request(
            &self.inner.target,
            method,
            path,
            key,
            body,
            self.inner.cfg.io_timeout,
        )
        .await
    }

    async fn ok(&self, r: HttpResponse) -> Result<HttpResponse, Error> {
        if (200..300).contains(&r.status) {
            Ok(r)
        } else {
            Err(Error::Status {
                status: r.status,
                message: r.error_message().unwrap_or_else(|| r.text()),
            })
        }
    }

    /// `GET path` with the stored key, requiring 2xx, parsed as JSON.
    pub async fn get_json<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, Error> {
        let r = self.request("GET", path, None).await?;
        self.ok(r).await?.json()
    }

    /// `PUT path` with a JSON body (only the Local listener accepts config writes).
    pub async fn put_json<B: Serialize, T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, Error> {
        let bytes = serde_json::to_vec(body).map_err(|e| Error::Protocol(e.to_string()))?;
        let r = self.request("PUT", path, Some(&bytes)).await?;
        self.ok(r).await?.json()
    }

    /// `POST path` with an optional JSON body.
    pub async fn post_json<B: Serialize, T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, Error> {
        let bytes = match body {
            Some(b) => Some(serde_json::to_vec(b).map_err(|e| Error::Protocol(e.to_string()))?),
            None => None,
        };
        let r = self.request("POST", path, bytes.as_deref()).await?;
        self.ok(r).await?.json()
    }

    pub async fn get_info(&self) -> Result<Info, Error> {
        self.get_json("/api/info").await
    }

    pub async fn get_state(&self) -> Result<State, Error> {
        self.get_json("/api/state").await
    }

    pub async fn get_config(&self) -> Result<Config, Error> {
        self.get_json("/api/config").await
    }

    /// USB handshake: `GET /api/pair`, stores the minted key.
    pub async fn pair_usb(&self) -> Result<PairData, Error> {
        let r = self
            .request_with_key("GET", "/api/pair", None, None)
            .await?;
        let data: PairData = self.ok(r).await?.json()?;
        self.set_key(Some(data.key.clone()));
        Ok(data)
    }

    /// Wi-Fi pairing: `POST /api/pair/claim` over the pinned connection, stores the minted key.
    pub async fn claim(&self, code: &str, device: &str) -> Result<PairClaimResponse, Error> {
        let body = PairClaimRequest {
            code: code.to_string(),
            device: device.to_string(),
        };
        let bytes = serde_json::to_vec(&body).map_err(|e| Error::Protocol(e.to_string()))?;
        let r = self
            .request_with_key("POST", "/api/pair/claim", None, Some(&bytes))
            .await?;
        let resp: PairClaimResponse = self.ok(r).await?.json()?;
        self.set_key(Some(resp.key.clone()));
        Ok(resp)
    }

    // ---- observation ----------------------------------------------------------------------

    /// Watch the connection state.
    pub fn conn_state(&self) -> watch::Receiver<ConnState> {
        self.inner.state_tx.subscribe()
    }

    pub fn current_state(&self) -> ConnState {
        *self.inner.state_tx.borrow()
    }

    /// Wait until the state equals `want`.
    pub async fn wait_state(&self, want: ConnState, dur: Duration) -> bool {
        let mut rx = self.conn_state();
        timeout(dur, async {
            loop {
                if *rx.borrow_and_update() == want {
                    return true;
                }
                if rx.changed().await.is_err() {
                    return false;
                }
            }
        })
        .await
        .unwrap_or(false)
    }

    /// Everything recorded so far, in order.
    pub fn recorded(&self) -> Vec<Recorded> {
        self.inner.log.lock().unwrap().clone()
    }

    /// Parsed SSE events received so far.
    pub fn events(&self) -> Vec<SseEvent> {
        self.recorded()
            .into_iter()
            .filter_map(|r| match r.rec {
                Record::Event(e) => Some(e),
                _ => None,
            })
            .collect()
    }

    /// `stats` events received so far with their arrival times.
    pub fn stats_events(&self) -> Vec<(Instant, State)> {
        self.recorded()
            .into_iter()
            .filter_map(|r| match r.rec {
                Record::Event(SseEvent::Stats(s)) => Some((r.at, s)),
                _ => None,
            })
            .collect()
    }

    /// States obtained by polling while the stream was down.
    pub fn polled(&self) -> Vec<State> {
        self.recorded()
            .into_iter()
            .filter_map(|r| match r.rec {
                Record::Polled(s) => Some(s),
                _ => None,
            })
            .collect()
    }

    pub fn connect_count(&self) -> usize {
        self.count(|r| matches!(r, Record::Connected))
    }

    pub fn drop_count(&self) -> usize {
        self.count(|r| matches!(r, Record::Dropped(_)))
    }

    pub fn count(&self, f: impl Fn(&Record) -> bool) -> usize {
        self.inner
            .log
            .lock()
            .unwrap()
            .iter()
            .filter(|r| f(&r.rec))
            .count()
    }

    /// Poll the log every 20 ms until `pred` holds or `dur` elapses.
    pub async fn wait_until(&self, dur: Duration, pred: impl Fn(&[Recorded]) -> bool) -> bool {
        let end = Instant::now() + dur;
        loop {
            if pred(&self.recorded()) {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            sleep(Duration::from_millis(20)).await;
        }
    }

    // ---- stream ---------------------------------------------------------------------------

    /// Start following `/api/stream` with automatic reconnect and polling fallback.
    /// Only one stream per phone at a time.
    pub fn stream(&self) -> EventStream {
        assert!(
            !self.inner.streaming.swap(true, Ordering::SeqCst),
            "SimPhone::stream called twice"
        );
        let (tx, rx) = mpsc::unbounded_channel();
        let inner = self.inner.clone();
        let task = tokio::spawn(supervise(inner.clone(), tx));
        EventStream {
            rx,
            task,
            inner: self.inner.clone(),
        }
    }
}

async fn supervise(inner: Arc<Inner>, tx: mpsc::UnboundedSender<SseEvent>) {
    let mut attempt: u32 = 0;
    let mut last_poll_ev: u64 = 0;
    loop {
        let (connected, reason) = run_stream(&inner, &tx).await;
        if connected {
            attempt = 0;
            inner.record(Record::Dropped(reason));
        } else {
            inner.record(Record::ConnectFailed(reason));
        }
        inner.set_state(ConnState::Offline);
        let delay = inner.cfg.backoff(attempt);
        attempt = attempt.saturating_add(1);
        let deadline = tokio::time::Instant::now() + delay;
        let mut next_poll = tokio::time::Instant::now();
        loop {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                break;
            }
            if now >= next_poll {
                poll_once(&inner, &mut last_poll_ev).await;
                next_poll = tokio::time::Instant::now() + inner.cfg.poll_interval;
            }
            tokio::time::sleep_until(next_poll.min(deadline)).await;
        }
    }
}

async fn poll_once(inner: &Inner, last_ev: &mut u64) {
    let path = format!("/api/state?ev={last_ev}");
    let key = inner.key();
    match http::request(
        &inner.target,
        "GET",
        &path,
        key.as_deref(),
        None,
        inner.cfg.io_timeout,
    )
    .await
    {
        Ok(r) if r.status == 304 => {}
        Ok(r) if r.status == 200 => match r.json::<State>() {
            Ok(s) => {
                *last_ev = s.ev;
                inner.record(Record::Polled(s));
            }
            Err(e) => inner.record(Record::PollFailed(e.to_string())),
        },
        Ok(r) => inner.record(Record::PollFailed(format!("status {}", r.status))),
        Err(e) => inner.record(Record::PollFailed(e.to_string())),
    }
}

/// Run one stream connection until it ends; returns `(was_connected, reason)`.
async fn run_stream(inner: &Inner, tx: &mpsc::UnboundedSender<SseEvent>) -> (bool, String) {
    match run_stream_inner(inner, tx).await {
        Ok(never) => match never {},
        Err(e) => e,
    }
}

async fn run_stream_inner(
    inner: &Inner,
    tx: &mpsc::UnboundedSender<SseEvent>,
) -> Result<std::convert::Infallible, (bool, String)> {
    let fail = |connected: bool| move |e: Error| (connected, e.to_string());
    let mut io: BoxIo = http::connect(&inner.target, inner.cfg.io_timeout)
        .await
        .map_err(fail(false))?;
    let key = inner.key();
    http::write_request(
        &mut io,
        inner.target.addr(),
        "GET",
        "/api/stream",
        key.as_deref(),
        None,
    )
    .await
    .map_err(fail(false))?;
    let head = timeout(inner.cfg.io_timeout, http::read_head(&mut io))
        .await
        .map_err(|_| (false, "timeout waiting for response head".to_string()))?
        .map_err(fail(false))?;
    if head.status != 200 {
        return Err((false, format!("stream status {}", head.status)));
    }
    inner.set_state(match inner.target {
        Target::Plain(_) => ConnState::Usb,
        Target::Pinned { .. } => ConnState::Wifi,
    });
    inner.record(Record::Connected);

    let chunked = head.is_chunked();
    let mut dec = ChunkDecoder::new();
    let mut parser = SseParser::new();
    let mut pending: Vec<u8> = Vec::new();
    let mut raw = head.leftover;
    let mut buf = [0u8; 8192];
    loop {
        // Decode what we have (the head leftover first, then each read).
        let mut payload = Vec::new();
        if chunked {
            dec.feed(&raw, &mut payload).map_err(fail(true))?;
        } else {
            payload = std::mem::take(&mut raw);
        }
        raw.clear();
        pending.extend_from_slice(&payload);
        let valid = match std::str::from_utf8(&pending) {
            Ok(s) => s.len(),
            Err(e) => e.valid_up_to(),
        };
        if valid > 0 {
            let text = String::from_utf8_lossy(&pending[..valid]).into_owned();
            pending.drain(..valid);
            for ev in parser.push(&text) {
                match ev.parse() {
                    Ok(e) => {
                        inner.record(Record::Event(e.clone()));
                        let _ = tx.send(e);
                    }
                    Err(err) => inner.record(Record::BadEvent(ev.event.clone(), err.to_string())),
                }
            }
        }
        if chunked && dec.is_done() {
            return Err((true, "stream ended (final chunk)".into()));
        }
        match timeout(inner.cfg.stall, io.read(&mut buf)).await {
            Err(_) => return Err((true, format!("stall: no data for {:?}", inner.cfg.stall))),
            Ok(Ok(0)) => return Err((true, "eof".into())),
            Ok(Ok(n)) => raw = buf[..n].to_vec(),
            Ok(Err(e)) => return Err((true, format!("read error: {e}"))),
        }
    }
}
