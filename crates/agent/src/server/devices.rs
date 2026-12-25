//! Paired phones (list, rename, revoke, what the phone reports) and the wallpaper image.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State as AxState};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rustbox_protocol::KEY_HEADER;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::hub::Hub;
use super::routes::ApiError;

/// Largest accepted upload; the stored image is much smaller.
pub const MAX_WALLPAPER_UPLOAD: usize = 16 * 1024 * 1024;
/// The stored wallpaper fits this box (px).
pub const WALLPAPER_MAX_SIDE: u32 = 1280;
const WALLPAPER_FILE: &str = "wallpaper.jpg";

/// While alive, the phone owning the stream shows as online.
pub struct PresenceGuard {
    hub: Arc<Hub>,
    hash: String,
}

impl PresenceGuard {
    /// `None` when the request carries no valid key (local editor streams).
    pub fn open(hub: &Arc<Hub>, headers: &HeaderMap) -> Option<PresenceGuard> {
        let key = headers.get(KEY_HEADER)?.to_str().ok()?;
        let hash = hub.store.hash_of_valid_key(key)?;
        hub.store.stream_event(&hash, true);
        Some(PresenceGuard {
            hub: hub.clone(),
            hash,
        })
    }
}

impl Drop for PresenceGuard {
    fn drop(&mut self) {
        self.hub.store.stream_event(&self.hash, false);
    }
}

pub fn routes() -> Router<Arc<Hub>> {
    Router::new()
        .route("/api/phones", get(list_phones))
        .route(
            "/api/phones/{id}",
            axum::routing::put(rename).delete(revoke),
        )
        .route("/api/phone/report", post(report))
        .route(
            "/api/wallpaper",
            get(get_wallpaper)
                .put(put_wallpaper)
                .delete(delete_wallpaper),
        )
        .layer(axum::extract::DefaultBodyLimit::max(MAX_WALLPAPER_UPLOAD))
}

async fn list_phones(AxState(h): AxState<Arc<Hub>>) -> Json<serde_json::Value> {
    let latest = h.phone_app.current().map(|a| a.lib_sha256);
    Json(json!({ "phones": h.store.phones(), "now": h.clock.now_ms(), "app": latest }))
}

#[derive(Deserialize)]
struct NameBody {
    name: String,
}

fn io_err(e: std::io::Error) -> ApiError {
    if e.kind() == std::io::ErrorKind::InvalidInput {
        ApiError::new(StatusCode::BAD_REQUEST, "the name must not be empty")
    } else {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("cannot save: {e}"),
        )
    }
}

async fn rename(
    AxState(h): AxState<Arc<Hub>>,
    Path(id): Path<String>,
    Json(b): Json<NameBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    match h.store.rename_phone(&id, &b.name).map_err(io_err)? {
        true => Ok(Json(json!({ "phones": h.store.phones() }))),
        false => Err(ApiError::new(StatusCode::NOT_FOUND, "no such phone")),
    }
}

async fn revoke(
    AxState(h): AxState<Arc<Hub>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    match h.store.revoke_phone(&id).map_err(io_err)? {
        true => Ok(Json(json!({ "phones": h.store.phones() }))),
        false => Err(ApiError::new(StatusCode::NOT_FOUND, "no such phone")),
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ReportBody {
    name: Option<String>,
    page: Option<String>,
    /// SHA-256 of the program the phone runs.
    app: Option<String>,
    screen: Option<(u32, u32)>,
    lang: String,
}

/// `POST /api/phone/report`: the phone says how it is called and which page it shows.
async fn report(
    AxState(h): AxState<Arc<Hub>>,
    headers: HeaderMap,
    Json(b): Json<ReportBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let key = headers
        .get(KEY_HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    h.store
        .report(key, b.name.as_deref(), b.page.as_deref())
        .map_err(io_err)?;
    if let Some(app) = &b.app {
        h.store.report_app(key, app);
    }
    if let Some(screen) = b.screen {
        h.store.report_look(key, screen, &b.lang);
    }
    Ok(Json(json!({ "ok": true })))
}

fn wallpaper_path(h: &Hub) -> std::path::PathBuf {
    h.store.dir().join(WALLPAPER_FILE)
}

async fn get_wallpaper(AxState(h): AxState<Arc<Hub>>) -> Response {
    match std::fs::read(wallpaper_path(&h)) {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg")),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => ApiError::new(StatusCode::NOT_FOUND, "no wallpaper").into_response(),
    }
}

/// Decode any PNG/JPEG, fit it into [`WALLPAPER_MAX_SIDE`] and re-encode as JPEG.
pub fn downscale(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let img = image::load_from_memory(bytes).map_err(|_| "not a PNG or JPEG image".to_string())?;
    let img = crate::picture::opaque(img);
    let img = if img.width() > WALLPAPER_MAX_SIDE || img.height() > WALLPAPER_MAX_SIDE {
        img.thumbnail(WALLPAPER_MAX_SIDE, WALLPAPER_MAX_SIDE)
    } else {
        img
    };
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::Cursor::new(&mut out), 82)
        .encode_image(&img.to_rgb8())
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// Short alphanumeric revision of the stored bytes (what `theme.wallpaper` holds).
pub fn revision(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))[..12].to_string()
}

async fn put_wallpaper(
    AxState(h): AxState<Arc<Hub>>,
    body: Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    let jpg = tokio::task::spawn_blocking(move || downscale(&body))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "image task failed"))?
        .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e))?;
    crate::store::write_atomic(&wallpaper_path(&h), &jpg)
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "rev": revision(&jpg), "bytes": jpg.len() })))
}

async fn delete_wallpaper(AxState(h): AxState<Arc<Hub>>) -> Json<serde_json::Value> {
    let _ = std::fs::remove_file(wallpaper_path(&h));
    Json(json!({ "ok": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downscale_fits_and_rejects_garbage() {
        let img = image::RgbImage::from_pixel(3000, 1500, image::Rgb([10, 200, 30]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(
                &mut std::io::Cursor::new(&mut png),
                image::ImageOutputFormat::Png,
            )
            .unwrap();
        let jpg = downscale(&png).unwrap();
        let back = image::load_from_memory(&jpg).unwrap();
        assert_eq!((back.width(), back.height()), (1280, 640));
        assert_eq!(revision(&jpg).len(), 12);
        assert!(revision(&jpg).chars().all(|c| c.is_ascii_alphanumeric()));
        assert!(downscale(b"not an image").is_err());
    }
}
