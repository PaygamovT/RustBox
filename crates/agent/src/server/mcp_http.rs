//! MCP over HTTP for an AI app outside this computer (claude.ai through a tunnel). A listener of
//! its own on loopback that serves `POST /mcp` and nothing else: the tasks and the note. It only
//! starts once a key exists (`rustbox-agent mcp-key`), and every request must carry that key.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State as AxState};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
use subtle::ConstantTimeEq;

use super::hub::Hub;
use crate::mcp;
use crate::providers::tasks;
use crate::store::{generate_key, write_atomic};

const FILE: &str = "mcp-key.txt";
const MAX_BODY: usize = 64 * 1024;

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// The key, if one was made.
pub fn key(dir: &Path) -> Option<String> {
    let k = std::fs::read_to_string(path(dir)).ok()?.trim().to_string();
    (k.len() >= 32).then_some(k)
}

/// The key, made on first use.
pub fn key_or_new(dir: &Path) -> std::io::Result<String> {
    if let Some(k) = key(dir) {
        return Ok(k);
    }
    let k = generate_key();
    std::fs::create_dir_all(dir)?;
    write_atomic(&path(dir), k.as_bytes())?;
    Ok(k)
}

#[derive(Clone)]
struct Door {
    hub: Arc<Hub>,
    key: Arc<str>,
}

pub fn router(hub: Arc<Hub>, key: String) -> Router {
    Router::new()
        .route("/mcp", post(message))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .with_state(Door {
            hub,
            key: key.into(),
        })
}

/// What a refused value looks like, without any of its text.
fn describe(sent: &str, key: &str) -> String {
    let about = if let Some(at) = sent.find(key) {
        let after = sent.len() - at - key.len();
        format!("holds the right key with {at} characters before it and {after} after")
    } else if sent.contains("rustbox-agent") {
        "is the command that prints the key, not the key".to_string()
    } else {
        let spaces = sent.chars().filter(|c| c.is_whitespace()).count();
        format!("does not hold the key, {spaces} spaces")
    };
    format!("{} characters, {about}", sent.len())
}

/// What the last refused request carried, for finding a mistyped key. Never the text itself.
fn note_refusal(dir: &Path, headers: &HeaderMap, key: &str) {
    let seen: Vec<String> = [header::AUTHORIZATION.as_str(), "x-api-key"]
        .iter()
        .filter_map(|n| {
            let sent = headers.get(*n)?.to_str().unwrap_or("");
            Some(format!("{n}: {}", describe(sent, key)))
        })
        .collect();
    let seen = if seen.is_empty() {
        "no key sent".to_string()
    } else {
        seen.join(", ")
    };
    let _ = write_atomic(&dir.join("mcp-refused.txt"), seen.as_bytes());
}

/// `Authorization: Bearer <key>` or `X-API-Key: <key>`.
fn allowed(headers: &HeaderMap, key: &str) -> bool {
    let value = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let sent = value(header::AUTHORIZATION.as_str())
        .map(|v| v.strip_prefix("Bearer ").unwrap_or(v))
        .or_else(|| value("x-api-key"))
        .unwrap_or("");
    bool::from(sent.trim().as_bytes().ct_eq(key.as_bytes()))
}

async fn message(AxState(d): AxState<Door>, headers: HeaderMap, body: Bytes) -> Response {
    if !allowed(&headers, &d.key) {
        note_refusal(&d.hub.ctx.data_dir, &headers, &d.key);
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(msg) = serde_json::from_slice::<Value>(&body) else {
        let error = json!({ "code": -32700, "message": "parse error" });
        let reply = json!({ "jsonrpc": "2.0", "id": null, "error": error });
        return (StatusCode::BAD_REQUEST, Json(reply)).into_response();
    };
    let ctx = d.hub.ctx.clone();
    let job = tokio::task::spawn_blocking(move || {
        mcp::answer(&msg, &|b| {
            let op = b["op"].as_str().unwrap_or("");
            let doc = tasks::apply(&ctx.data_dir, &tasks::today(), ctx.clock.now_ms(), op, b)?;
            Ok(doc.to_string())
        })
    });
    match job.await {
        Ok(Some(reply)) => {
            d.hub.feeds.poke(&["tasks".to_string()]);
            Json(reply).into_response()
        }
        // notifications get no answer
        Ok(None) => StatusCode::ACCEPTED.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::describe;

    #[test]
    fn a_refusal_is_described_without_its_text() {
        let key = "k".repeat(64);
        assert_eq!(
            describe(&format!("Token {key}!"), &key),
            "71 characters, holds the right key with 6 characters before it and 1 after"
        );
        assert!(describe("& C:\\rustbox-agent.exe mcp-key", &key).contains("is the command"));
        let other = describe("some secret", &key);
        assert_eq!(other, "11 characters, does not hold the key, 1 spaces");
    }
}
