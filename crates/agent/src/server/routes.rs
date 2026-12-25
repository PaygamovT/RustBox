//! HTTP routes (`docs/PROTOCOL.md` section 2) and per-listener access rules.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path, Query, Request, State as AxState};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream::{self, Stream, StreamExt};
use rustbox_protocol::{
    builtin_templates, builtin_widget_defs, resolve_feed_ids, widget_def, ActionRequest,
    ActionResponse, Config, FeedEvent, FeedInfo, PairClaimRequest, PairClaimResponse, PairData,
    PairStart, SecretPut, SecretsList, SseEvent, KEY_HEADER, SSE_KEEPALIVE_SECS,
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
        .route("/api/feed/{id}", get(get_feed))
        .route("/api/draft-feed/{id}", get(get_draft_feed))
        .route("/api/feeds", get(list_feeds))
        .route("/api/action", post(post_action))
        .route(
            "/api/widget-data/{page}/{widget}",
            get(get_widget_data).put(put_widget_data),
        )
        .route("/api/secrets", get(get_secrets).put(put_secrets))
        .route("/api/push/{key}", post(post_push))
        .route("/api/notify", post(post_notify))
        .route("/api/notify/sources", get(notify_sources))
        .route("/api/notify/mute", axum::routing::put(notify_mute))
        .route("/api/hook/{tool}", post(post_hook))
        .route("/api/prompt/{id}", post(post_prompt))
        .merge(super::plugin_routes::routes())
        .merge(super::places_route::routes())
        .merge(super::tasks_routes::routes())
        .route("/api/pair", get(pair_usb))
        .route("/api/pair/start", post(pair_start))
        .route("/api/pair/cancel", post(pair_cancel))
        .route("/api/pair/status", get(pair_status))
        .route("/api/pair/claim", post(pair_claim))
        .merge(super::devices::routes())
        .merge(super::phone_app::routes())
        .route(
            rustbox_protocol::voice::VOICE_PATH,
            get(move |st: AxState<Arc<Hub>>, req: Request| super::voice_route::open(st, kind, req)),
        )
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
    pub(super) fn new(code: StatusCode, msg: impl Into<String>) -> Self {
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
    if matches!(path, "/api/tasks" | "/api/places")
        || path.starts_with("/api/hook/")
        || path.starts_with("/api/plugins/")
        || path.starts_with("/api/draft-feed/")
    {
        return true;
    }
    if path == "/api/phones" || path.starts_with("/api/phones/") {
        return true; // the paired-phone list belongs to the PC's editor
    }
    matches!(
        (method, path),
        (&Method::PUT, "/api/config")
            | (_, "/api/feeds")
            | (_, "/api/secrets")
            | (_, "/api/notify/sources")
            | (_, "/api/notify/mute")
            | (_, "/api/plugins")
            | (&Method::PUT | &Method::DELETE, "/api/wallpaper")
            | (_, "/api/pair/start")
            | (_, "/api/pair/cancel")
            | (_, "/api/pair/status")
    )
}

/// Does the request come from a program or a page of this PC? A website that is open in its browser
/// can send requests to 127.0.0.1 as well, and the local listener asks for no key. Such requests
/// give themselves away: by `Origin` or `Sec-Fetch-Site`, and by `Host` when the site has pointed
/// its own name at this machine.
fn from_this_pc(path: &str, headers: &HeaderMap) -> bool {
    let text = |name: &str| headers.get(name).map(|v| v.to_str().unwrap_or("?"));
    let host = text("host");
    let loopback = |authority: &str| {
        let name = match authority.rsplit_once(':') {
            Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
            _ => authority,
        };
        matches!(name, "127.0.0.1" | "localhost" | "[::1]")
    };
    let own_page = |origin: &str| origin.split_once("://").map(|(_, authority)| authority) == host;
    let other_site = matches!(text("sec-fetch-site"), Some("cross-site" | "same-site"));
    host.is_none_or(loopback)
        && text("origin").is_none_or(own_page)
        // a link to the editor may stand anywhere
        && !(other_site && path.starts_with("/api/"))
}

/// Access control. Local: open to this PC, closed to websites in its browser. USB/LAN: local-only
/// routes answer 403; everything else needs a valid `X-RustBox-Key`, except `POST /api/pair/claim` on LAN (the phone has no key yet) and
/// `GET /api/pair` on USB (the key is minted there; trust comes from the authorised USB link).
async fn guard(AxState(g): AxState<Guard>, req: Request, next: Next) -> Response {
    let (m, p) = (req.method().clone(), req.uri().path().to_string());
    let forbid = |msg: &str| ApiError::new(StatusCode::FORBIDDEN, msg).into_response();
    if g.kind != Kind::Lan && !from_this_pc(&p, req.headers()) {
        return forbid("open the editor at http://127.0.0.1, other websites have no access");
    }
    if g.kind == Kind::Local {
        return next.run(req).await;
    }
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
    if key.is_empty() || !g.hub.store.verify_and_touch(key, g.hub.clock.now_ms()) {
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
    headers: HeaderMap,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let guard = h.attach_client();
    let presence = super::devices::PresenceGuard::open(&h, &headers);
    let rx = h.subscribe();
    let mut initial = vec![SseEvent::Hello(h.info()), SseEvent::Config(h.config())];
    initial.extend(h.feeds.cached_active().into_iter().map(SseEvent::Feed));
    if let Some(s) = h.fresh_latest() {
        initial.push(SseEvent::Stats(s));
    }
    let live = BroadcastStream::new(rx).filter_map(|r| std::future::ready(r.ok()));
    let s = stream::iter(initial).chain(live).map(move |e| {
        let _keep = (&guard, &presence); // dropped with the stream: detaches the client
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

// ---- protocol v2: widget platform ------------------------------------------------------------

/// How long an action handler may run.
const ACTION_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest accepted secret value.
const MAX_SECRET_BYTES: usize = 16 * 1024;

async fn get_feed(
    AxState(h): AxState<Arc<Hub>>,
    Path(id): Path<String>,
) -> Result<Json<FeedEvent>, ApiError> {
    match h.feeds.get(&id).await {
        Some(e) => Ok(Json(e)),
        None => Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "unknown or inactive feed",
        )),
    }
}

/// For a widget of the editor's draft: its feed becomes active only when it is saved.
async fn get_draft_feed(
    AxState(h): AxState<Arc<Hub>>,
    Path(id): Path<String>,
) -> Result<Json<FeedEvent>, ApiError> {
    let event = h.feeds.get_draft(&id).await;
    let unknown = || ApiError::new(StatusCode::NOT_FOUND, "unknown feed");
    event.map(Json).ok_or_else(unknown)
}

async fn list_feeds(AxState(h): AxState<Arc<Hub>>) -> Json<Vec<FeedInfo>> {
    Json(h.feeds.list())
}

fn action_reply(code: StatusCode, r: ActionResponse) -> Response {
    (code, Json(r)).into_response()
}

fn action_error(code: StatusCode, msg: impl Into<String>) -> Response {
    action_reply(
        code,
        ActionResponse {
            ok: false,
            data: None,
            error: Some(msg.into()),
        },
    )
}

async fn post_action(AxState(h): AxState<Arc<Hub>>, headers: HeaderMap, body: Bytes) -> Response {
    let who = headers
        .get(KEY_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(crate::store::hash_key)
        .unwrap_or_else(|| "local".into());
    if !h.action_limiter.allow(&who, h.clock.now_ms()) {
        return action_error(
            StatusCode::TOO_MANY_REQUESTS,
            "rate limit: 20 actions per second",
        );
    }
    let req: ActionRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => return action_error(StatusCode::BAD_REQUEST, format!("invalid JSON: {e}")),
    };
    if !(req.args.is_null() || req.args.is_object()) {
        return action_error(StatusCode::BAD_REQUEST, "args must be an object or null");
    }
    let config = h.config();
    let Some(page) = config.pages.iter().find(|p| p.enabled && p.id == req.page) else {
        return action_error(
            StatusCode::BAD_REQUEST,
            format!("unknown page '{}'", req.page),
        );
    };
    // a `stack` forwards its children's actions as `<stack id>.<index>`
    let found = page
        .widgets
        .iter()
        .find(|w| w.id == req.widget)
        .cloned()
        .or_else(|| {
            page.widgets
                .iter()
                .filter(|w| w.kind == "stack")
                .flat_map(rustbox_protocol::stack_children)
                .find(|c| c.id == req.widget && c.kind != "stack")
        });
    let Some(widget) = &found else {
        return action_error(
            StatusCode::BAD_REQUEST,
            format!("unknown widget '{}'", req.widget),
        );
    };
    let declared = widget_def(&widget.kind).is_some_and(|d| d.actions.contains(&req.action));
    if !declared {
        return action_error(
            StatusCode::BAD_REQUEST,
            format!(
                "widget type '{}' does not declare action '{}'",
                widget.kind, req.action
            ),
        );
    }
    let Some(handler) = h.registry.action_handler(&req.action) else {
        return action_error(
            StatusCode::NOT_FOUND,
            format!("no handler for action '{}'", req.action),
        );
    };
    let (ctx, w, action, args) = (h.ctx.clone(), widget.clone(), req.action.clone(), req.args);
    let job = tokio::task::spawn_blocking(move || handler.handle(&ctx, &w, &action, &args));
    let failed =
        |e: String| action_error(StatusCode::INTERNAL_SERVER_ERROR, h.ctx.secrets.redact(&e));
    match tokio::time::timeout(ACTION_TIMEOUT, job).await {
        Ok(Ok(Ok(data))) => {
            // The action probably changed what the widget's feeds report: refresh them now.
            h.feeds.poke(&resolve_feed_ids(widget));
            action_reply(
                StatusCode::OK,
                ActionResponse {
                    ok: true,
                    data: Some(data),
                    error: None,
                },
            )
        }
        Ok(Ok(Err(e))) => failed(format!("{e:#}")),
        Ok(Err(_)) => failed("action handler panicked".into()),
        Err(_) => failed("action timed out after 10 s".into()),
    }
}

/// The widget must exist in the current config (also keeps stray files from piling up).
fn widget_exists(h: &Hub, page: &str, widget: &str) -> Result<(), ApiError> {
    let ok = h
        .config()
        .pages
        .iter()
        .any(|p| p.id == page && p.widgets.iter().any(|w| w.id == widget));
    if ok {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "unknown page or widget",
        ))
    }
}

async fn get_widget_data(
    AxState(h): AxState<Arc<Hub>>,
    Path((page, widget)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    widget_exists(&h, &page, &widget)?;
    Ok(Json(h.ctx.widget_data.get(&page, &widget)))
}

async fn put_widget_data(
    AxState(h): AxState<Arc<Hub>>,
    Path((page, widget)): Path<(String, String)>,
    body: Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    use crate::platform::{WidgetDataError, MAX_WIDGET_DATA_BYTES};
    widget_exists(&h, &page, &widget)?;
    if body.len() > MAX_WIDGET_DATA_BYTES {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "widget data is limited to 64 KiB",
        ));
    }
    let data: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, format!("invalid JSON: {e}")))?;
    let ev = h
        .ctx
        .widget_data
        .put(&page, &widget, data)
        .map_err(|e| match e {
            WidgetDataError::TooLarge => {
                ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, e.to_string())
            }
            WidgetDataError::Io(_) => {
                ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
            }
        })?;
    let out = json!({ "rev": ev.rev });
    h.publish(SseEvent::WidgetData(ev));
    Ok(Json(out))
}

/// `POST /api/notify` `{title, text, level}`: adds a message to the `inbox` widget's list.
async fn post_notify(
    AxState(h): AxState<Arc<Hub>>,
    body: Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    if body.len() > 4096 {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "message too large",
        ));
    }
    let v: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "invalid JSON body"))?;
    let field = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("");
    let text = if field("text").is_empty() {
        field("message")
    } else {
        field("text")
    };
    let (dir, now) = (h.ctx.data_dir.clone(), h.clock.now_ms() as i64);
    let (title, text, level) = (
        field("title").to_string(),
        text.to_string(),
        field("level").to_string(),
    );
    let source = if field("source").is_empty() {
        "api".to_string()
    } else {
        field("source").to_string()
    };
    let att = crate::providers::hooks::attention_for(&dir);
    tokio::task::spawn_blocking(move || {
        crate::providers::web_accounts::inbox::push(&dir, &title, &text, &level, now)?;
        att.notify(&source, &title, &text, &level, now);
        Ok::<_, anyhow::Error>(())
    })
    .await
    .map_err(|_| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "cannot store the message",
        )
    })?
    .map_err(|_| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "the message is empty or cannot be stored",
        )
    })?;
    h.feeds.poke(&["attention".to_string()]);
    Ok(Json(json!({ "ok": true })))
}

/// Largest hook payload.
const MAX_HOOK_BYTES: usize = 64 * 1024;

/// `GET /api/notify/sources` (local): every notification source seen, with its mute state.
async fn notify_sources(AxState(h): AxState<Arc<Hub>>) -> Json<serde_json::Value> {
    let att = crate::providers::hooks::attention_for(&h.ctx.data_dir);
    Json(json!({ "sources": att.sources() }))
}

/// `PUT /api/notify/mute` (local) `{sources: ["claude", ...]}`: the muted sources get no toast.
async fn notify_mute(
    AxState(h): AxState<Arc<Hub>>,
    body: Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    let v: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "invalid JSON body"))?;
    let muted: std::collections::BTreeSet<String> = v["sources"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str())
                .map(|s| s.chars().take(30).collect())
                .take(100)
                .collect()
        })
        .unwrap_or_default();
    let att = crate::providers::hooks::attention_for(&h.ctx.data_dir);
    crate::providers::hooks::save_muted(&h.ctx.data_dir, &muted).map_err(|_| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "cannot save the mute list",
        )
    })?;
    att.set_muted(muted);
    Ok(Json(json!({ "sources": att.sources() })))
}

/// `POST /api/hook/<tool>?event=<name>&timeout=<secs>&on_timeout=deny|ask` (local listener,
/// header `X-RustBox-Hook-Token`). Answers `{decision, stdout, stderr, exit}` for `rustbox-hook`.
async fn post_hook(
    AxState(h): AxState<Arc<Hub>>,
    Path(tool): Path<String>,
    Query(q): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    use crate::providers::hooks::{self, adapt, Kind, Ticket};
    let token = headers
        .get("x-rustbox-hook-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !hooks::token_ok(&h.ctx.data_dir, token) {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid hook token",
        ));
    }
    if !adapt::TOOLS.contains(&tool.as_str()) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "unknown tool"));
    }
    if body.len() > MAX_HOOK_BYTES {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "hook payload larger than 64 KiB",
        ));
    }
    let payload: serde_json::Value =
        serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
    let event_name = q.get("event").cloned().unwrap_or_default();
    let ev = adapt::parse(
        &tool,
        Some(&event_name)
            .filter(|e| !e.is_empty())
            .map(|s| s.as_str()),
        &payload,
    );
    let att = hooks::attention_for(&h.ctx.data_dir);
    let now = h.clock.now_ms() as i64;
    let out = |r: adapt::Reply, decision: &str| {
        Json(
            json!({ "decision": decision, "stdout": r.stdout, "stderr": r.stderr, "exit": r.exit }),
        )
    };
    if ev.kind != Kind::Permission {
        att.event(&tool, &ev, now);
        h.feeds
            .poke(&["attention".to_string(), "ai-sessions".to_string()]);
        return Ok(out(adapt::Reply::none(), "none"));
    }
    let secs = q
        .get("timeout")
        .and_then(|t| t.parse::<u64>().ok())
        .unwrap_or(120)
        .clamp(5, 300);
    let ask_on_timeout = q.get("on_timeout").is_some_and(|v| v == "ask");
    let ttl = std::time::Duration::from_secs(secs);
    let name = if event_name.is_empty() {
        payload["hook_event_name"]
            .as_str()
            .unwrap_or("")
            .to_string()
    } else {
        event_name
    };
    let ticket = att.begin_prompt(&tool, &ev, now, ttl);
    h.feeds
        .poke(&["attention".to_string(), "ai-sessions".to_string()]);
    let (decision, why) = match ticket {
        Ticket::Auto => (Some(hooks::Decision::Always), ""),
        Ticket::Refused => (
            Some(hooks::Decision::Deny),
            "too many open prompts on the phone",
        ),
        Ticket::Pending(id) => {
            let a = att.clone();
            let d = tokio::task::spawn_blocking(move || a.wait(id, ttl))
                .await
                .ok()
                .flatten();
            h.feeds
                .poke(&["attention".to_string(), "ai-sessions".to_string()]);
            match d {
                Some(d) => (Some(d), "Denied from the phone"),
                None if ask_on_timeout => (None, ""),
                None => (
                    Some(hooks::Decision::Deny),
                    "No answer from the phone in time",
                ),
            }
        }
    };
    let label = match decision {
        Some(hooks::Decision::Deny) => "deny",
        Some(_) => "allow",
        None => "ask",
    };
    Ok(out(adapt::reply(&tool, &name, decision, why), label))
}

/// `POST /api/prompt/<id>` `{decision: "allow"|"deny"|"always"}`: the phone answers a prompt.
async fn post_prompt(
    AxState(h): AxState<Arc<Hub>>,
    Path(id): Path<u64>,
    body: Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    use crate::providers::hooks::Decision;
    let v: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "invalid JSON body"))?;
    let d = match v["decision"].as_str() {
        Some("allow") => Decision::Allow,
        Some("deny") => Decision::Deny,
        Some("always") => Decision::Always,
        _ => {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "decision must be allow, deny or always",
            ))
        }
    };
    let att = crate::providers::hooks::attention_for(&h.ctx.data_dir);
    if !att.decide(id, d) {
        return Err(ApiError::new(
            StatusCode::GONE,
            "the request was already answered or expired",
        ));
    }
    h.feeds
        .poke(&["attention".to_string(), "ai-sessions".to_string()]);
    Ok(Json(json!({ "ok": true })))
}

async fn get_secrets(AxState(h): AxState<Arc<Hub>>) -> Json<SecretsList> {
    Json(SecretsList {
        keys: h.ctx.secrets.names(),
    })
}

/// `POST /api/push/<key>[?ttl=secs]`: the value of a `push` widget (JSON body, or plain text).
async fn post_push(
    AxState(h): AxState<Arc<Hub>>,
    Path(key): Path<String>,
    Query(q): Query<std::collections::HashMap<String, String>>,
    body: Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    let ttl = q.get("ttl").and_then(|t| t.parse::<u64>().ok());
    crate::providers::web_public::push::set(
        &key,
        crate::providers::web_public::push::parse_body(&body),
        ttl,
        h.clock.now_ms(),
    )
    .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}

async fn put_secrets(
    AxState(h): AxState<Arc<Hub>>,
    body: Bytes,
) -> Result<Json<SecretsList>, ApiError> {
    let put: SecretPut = serde_json::from_slice(&body)
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "invalid JSON body"))?;
    if !crate::platform::valid_secret_name(&put.name) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "secret name must be 1-64 characters of A-Z a-z 0-9 _ . -",
        ));
    }
    if put
        .value
        .as_ref()
        .is_some_and(|v| v.len() > MAX_SECRET_BYTES)
    {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "secret value too long",
        ));
    }
    h.ctx
        .secrets
        .set(&put.name, put.value)
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "cannot save secrets"))?;
    Ok(Json(SecretsList {
        keys: h.ctx.secrets.names(),
    }))
}
