//! HTTP routes (`docs/PROTOCOL.md` section 2) and per-listener access rules.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Query, Request, State as AxState};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream::{self, Stream, StreamExt};
use rustbox_protocol::{
    builtin_templates, builtin_widget_defs, Config, PairClaimRequest, PairClaimResponse, PairData,
    PairStart, SseEvent, KEY_HEADER, SSE_KEEPALIVE_SECS,
};
use serde::Deserialize;
use serde_json::json;
use tokio_stream::wrappers::BroadcastStream;

use super::hub::Hub;
use crate::pairing::{build_pair_start, lan_hosts, PairError};
use crate::store::generate_key;

/// Which listener a router instance serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Loopback, no key; serves everything.
    Local,
    /// Plain HTTP on loopback, reached through `adb reverse`; key required.
    Usb,
    /// HTTPS on the LAN; key required except for `POST /api/pair/claim`.
    Lan,
}

#[derive(Clone)]
struct Guard {
    hub: Arc<Hub>,
    kind: Kind,
}

/// Build the router for one listener. `extra` (Local only) is mounted as the fallback, i.e. it
/// serves `/` and anything not under the API.
pub fn router(hub: Arc<Hub>, kind: Kind) -> Router {
    router_with(hub, kind, None)
}

pub fn router_with(hub: Arc<Hub>, kind: Kind, extra: Option<Router>) -> Router {
    let api = Router::new()
        .route("/api/info", get(info))
        .route("/api/state", get(state))
        .route("/api/stream", get(stream_events))
        .route("/api/config", get(get_config).put(put_config))
        .route("/api/templates", get(templates))
        .route("/api/widgets", get(widgets))
        .route("/api/latency", get(latency))
        .route("/api/pair", get(pair_usb))
        .route("/api/pair/start", post(pair_start))
        .route("/api/pair/cancel", post(pair_cancel))
        .route("/api/pair/status", get(pair_status))
        .route("/api/pair/claim", post(pair_claim))
        .with_state(hub.clone());
    let api = match extra {
        Some(r) if kind == Kind::Local => api.fallback_service(r),
        _ if kind == Kind::Local => api.route("/", get(placeholder)),
        _ => api,
    };
    api.layer(from_fn_with_state(Guard { hub, kind }, guard))
}

async fn placeholder() -> Html<&'static str> {
    Html("<!doctype html><title>RustBox</title><p>RustBox agent is running. The editor UI is not mounted.</p>")
}

pub struct ApiError(StatusCode, String);

impl ApiError {
    fn new(code: StatusCode, msg: impl Into<String>) -> Self {
        ApiError(code, msg.into())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

/// Is this request restricted to the Local listener?
fn local_only(method: &Method, path: &str) -> bool {
    if !path.starts_with("/api/") {
        return true; // `/` (editor UI) and everything else outside the API
    }
    matches!(
        (method, path),
        (&Method::PUT, "/api/config")
            | (_, "/api/pair/start")
            | (_, "/api/pair/cancel")
            | (_, "/api/pair/status")
    )
}

/// Access control. Local: open. USB/LAN: local-only routes answer 403; everything else needs a
/// valid `X-RustBox-Key`, except `POST /api/pair/claim` on LAN (the phone has no key yet) and
/// `GET /api/pair` on USB (the key is minted there; trust comes from the authorised USB link).
async fn guard(AxState(g): AxState<Guard>, req: Request, next: Next) -> Response {
    if g.kind == Kind::Local {
        return next.run(req).await;
    }
    let (m, p) = (req.method().clone(), req.uri().path().to_string());
    let forbid = |msg: &str| ApiError::new(StatusCode::FORBIDDEN, msg).into_response();
    if local_only(&m, &p) {
        return forbid("this route is only available locally");
    }
    if p == "/api/pair/claim" {
        return if g.kind == Kind::Lan {
            next.run(req).await
        } else {
            forbid("pairing codes are claimed over the LAN listener")
        };
    }
    if p == "/api/pair" {
        return if g.kind == Kind::Usb {
            next.run(req).await
        } else {
            forbid("this route is only available over USB or locally")
        };
    }
    let key = req
        .headers()
        .get(KEY_HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if key.is_empty() || !g.hub.store.verify_key(key) {
        return ApiError::new(StatusCode::UNAUTHORIZED, "missing or invalid key").into_response();
    }
    next.run(req).await
}

async fn info(AxState(h): AxState<Arc<Hub>>) -> Json<rustbox_protocol::Info> {
    Json(h.info())
}

#[derive(Deserialize)]
struct StateQuery {
    ev: Option<u64>,
}

async fn state(AxState(h): AxState<Arc<Hub>>, Query(q): Query<StateQuery>) -> Response {
    let s = h.current_state().await;
    if q.ev == Some(s.ev) {
        return StatusCode::NOT_MODIFIED.into_response();
    }
    Json(s).into_response()
}

async fn stream_events(
    AxState(h): AxState<Arc<Hub>>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let guard = h.attach_client();
    let rx = h.subscribe();
    let mut initial = vec![SseEvent::Hello(h.info()), SseEvent::Config(h.config())];
    if let Some(s) = h.fresh_latest() {
        initial.push(SseEvent::Stats(s));
    }
    let live = BroadcastStream::new(rx).filter_map(|r| std::future::ready(r.ok()));
    let s = stream::iter(initial).chain(live).map(move |e| {
        let _keep = &guard; // dropped with the stream: detaches the client
        Ok(Event::default().event(e.name()).data(e.data_json()))
    });
    Sse::new(s).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(SSE_KEEPALIVE_SECS))
            .text("keepalive"),
    )
}

async fn get_config(AxState(h): AxState<Arc<Hub>>) -> Json<Config> {
    Json(h.config())
}

async fn put_config(AxState(h): AxState<Arc<Hub>>, body: Bytes) -> Result<Json<Config>, ApiError> {
    let cfg: Config = serde_json::from_slice(&body)
        .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, format!("invalid JSON: {e}")))?;
    if let Err(errs) = cfg.validate() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, errs.join("; ")));
    }
    let stored = h
        .replace_config(cfg)
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(stored))
}

async fn templates() -> Json<Vec<rustbox_protocol::Template>> {
    Json(builtin_templates())
}

async fn widgets() -> Json<Vec<rustbox_protocol::WidgetDef>> {
    Json(builtin_widget_defs())
}

async fn latency(AxState(h): AxState<Arc<Hub>>) -> Json<serde_json::Value> {
    Json(json!({ "t": h.clock.now_ms() }))
}

async fn pair_start(AxState(h): AxState<Arc<Hub>>) -> Json<PairStart> {
    let port = h.info().lan_port;
    if !h.lan_effective() {
        return Json(PairStart {
            enabled: false,
            pc: h.pc.clone(),
            port,
            ..PairStart::default()
        });
    }
    let started = h.pairing.start();
    Json(build_pair_start(
        &h.pc,
        &h.identity.fingerprint,
        port,
        lan_hosts(),
        &started,
    ))
}

#[derive(Deserialize)]
struct CancelBody {
    attempt: u32,
}

async fn pair_cancel(
    AxState(h): AxState<Arc<Hub>>,
    Json(b): Json<CancelBody>,
) -> Json<serde_json::Value> {
    Json(json!({ "cancelled": h.pairing.cancel(b.attempt) }))
}

async fn pair_status(AxState(h): AxState<Arc<Hub>>) -> Json<serde_json::Value> {
    Json(json!({ "claims": h.pairing.claims() }))
}

fn mint_key(h: &Hub, device: &str) -> Result<String, ApiError> {
    let key = generate_key();
    h.store
        .add_key(&key, device, h.clock.now_ms())
        .map_err(|e| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("cannot save key: {e}"),
            )
        })?;
    Ok(key)
}

async fn pair_claim(
    AxState(h): AxState<Arc<Hub>>,
    Json(req): Json<PairClaimRequest>,
) -> Result<Json<PairClaimResponse>, ApiError> {
    match h.pairing.claim(req.code.trim()) {
        Ok(()) => {}
        Err(PairError::NoCode) => {
            return Err(ApiError::new(StatusCode::GONE, "no active pairing code"))
        }
        Err(PairError::Expired) => {
            return Err(ApiError::new(StatusCode::GONE, "pairing code expired"))
        }
        Err(PairError::Wrong { remaining }) => {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                format!("wrong code, {remaining} attempts left"),
            ))
        }
    }
    let device = if req.device.trim().is_empty() {
        "phone"
    } else {
        req.device.trim()
    };
    let key = mint_key(&h, device)?;
    Ok(Json(PairClaimResponse {
        key,
        name: h.pc.clone(),
    }))
}

/// `GET /api/pair` (USB / Local): returns the Wi-Fi details plus a **freshly minted key** for the
/// calling phone. Only the key's SHA-256 is stored, so the same key cannot be handed out twice:
/// every call mints a new one. Keys labelled `usb` are capped (oldest dropped) so repeated calls
/// do not grow `agent.json` without bound.
async fn pair_usb(AxState(h): AxState<Arc<Hub>>) -> Result<Response, ApiError> {
    let key = mint_key(&h, "usb")?;
    let data = PairData {
        pc: h.pc.clone(),
        hosts: lan_hosts(),
        port: h.info().lan_port,
        fingerprint: h.identity.fingerprint.clone(),
        key,
    };
    let mut r = Json(data).into_response();
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(r)
}
