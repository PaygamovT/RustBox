//! Local-only `GET /api/places?q=<text>&lang=<code>`: cities for the editor's location field.

use std::sync::Arc;

use axum::extract::{Query, State as AxState};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;

use super::hub::Hub;
use super::routes::ApiError;
use crate::providers::weather_personal::{find_places, Endpoints};

pub fn routes() -> Router<Arc<Hub>> {
    Router::new().route("/api/places", get(places))
}

#[derive(Deserialize)]
struct Search {
    q: String,
    #[serde(default)]
    lang: String,
}

async fn places(AxState(h): AxState<Arc<Hub>>, Query(s): Query<Search>) -> Response {
    if s.q.chars().count() > 80 {
        return ApiError::new(StatusCode::BAD_REQUEST, "the search text is too long")
            .into_response();
    }
    let ctx = h.ctx.clone();
    let job = tokio::task::spawn_blocking(move || {
        let lang = rustbox_protocol::locale::normalize(&s.lang);
        find_places(&ctx.http, &Endpoints::default(), &s.q, lang)
    });
    match job.await {
        Ok(Ok(list)) => Json(list).into_response(),
        Ok(Err(e)) => ApiError::new(StatusCode::BAD_GATEWAY, format!("{e:#}")).into_response(),
        Err(_) => ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "failed").into_response(),
    }
}
