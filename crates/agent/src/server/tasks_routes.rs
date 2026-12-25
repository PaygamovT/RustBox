//! Local-only access to the task list: `GET /api/tasks` (the list), `POST /api/tasks`
//! (`{"op": "add", ...}`, used by the MCP server) and the page `/tasks` for the PC's browser.

use std::sync::Arc;

use axum::extract::State as AxState;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use super::hub::Hub;
use super::routes::ApiError;
use crate::providers::tasks;

pub fn routes() -> Router<Arc<Hub>> {
    Router::new()
        .route("/api/tasks", get(list).post(change))
        .route("/tasks", get(|| async { Html(include_str!("tasks.html")) }))
}

async fn list(AxState(h): AxState<Arc<Hub>>) -> Response {
    run(h, "list".into(), json!({})).await
}

/// `Json` insists on the JSON content type, so another web page cannot post here unasked.
async fn change(AxState(h): AxState<Arc<Hub>>, Json(body): Json<Value>) -> Response {
    let op = body["op"].as_str().unwrap_or("").to_string();
    run(h, op, body).await
}

async fn run(h: Arc<Hub>, op: String, args: Value) -> Response {
    let ctx = h.ctx.clone();
    let listing = op == "list";
    let job = tokio::task::spawn_blocking(move || {
        tasks::apply(
            &ctx.data_dir,
            &tasks::today(),
            ctx.clock.now_ms(),
            &op,
            &args,
        )
    });
    match job.await {
        Ok(Ok(doc)) => {
            if !listing {
                h.feeds.poke(&["tasks".to_string()]);
            }
            Json(doc).into_response()
        }
        Ok(Err(e)) => ApiError::new(StatusCode::BAD_REQUEST, format!("{e:#}")).into_response(),
        Err(_) => ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "failed").into_response(),
    }
}
