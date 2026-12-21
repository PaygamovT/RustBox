//! Local-only routes of the plugin manager (`docs/PLUGINS.md`): list, approve, revoke.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State as AxState};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use super::hub::Hub;
use crate::providers::plugins;

pub fn routes() -> Router<Arc<Hub>> {
    Router::new()
        .route("/api/plugins", get(list))
        .route("/api/plugins/{id}/approve", post(approve))
        .route("/api/plugins/{id}/revoke", post(revoke))
}

type Err = (StatusCode, Json<Value>);

fn err(code: StatusCode, msg: impl ToString) -> Err {
    (code, Json(json!({ "error": msg.to_string() })))
}

async fn list(AxState(h): AxState<Arc<Hub>>) -> Json<Value> {
    let dir = Arc::new(h.ctx.data_dir.clone());
    let v = tokio::task::spawn_blocking(move || plugins::list_json(&dir))
        .await
        .unwrap_or(Value::Null);
    Json(v)
}

async fn approve(
    AxState(h): AxState<Arc<Hub>>,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<Json<Value>, Err> {
    let v: Value = serde_json::from_slice(&body)
        .map_err(|_| err(StatusCode::BAD_REQUEST, "invalid JSON body"))?;
    let hash = v["hash"].as_str().unwrap_or("").to_string();
    let dir = h.ctx.data_dir.clone();
    tokio::task::spawn_blocking(move || plugins::approve(&dir, &id, &hash))
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "approval failed"))?
        .map_err(|e| err(StatusCode::CONFLICT, format!("{e:#}")))?;
    h.feeds.poke(&h.feeds.running());
    Ok(Json(json!({ "ok": true })))
}

async fn revoke(AxState(h): AxState<Arc<Hub>>, Path(id): Path<String>) -> Result<Json<Value>, Err> {
    plugins::revoke(&h.ctx.data_dir, &id)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")))?;
    Ok(Json(json!({ "ok": true })))
}
