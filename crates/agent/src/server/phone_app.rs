//! The phone app this agent hands out: `phone.json`, the native library and the APK, put into one
//! folder by `android/build.ps1`. Phones fetch them over their usual authenticated connection.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use axum::extract::State as AxState;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use rustbox_protocol::PhoneApp;
use sha2::{Digest, Sha256};

use super::hub::Hub;
use super::routes::ApiError;

const MANIFEST: &str = "phone.json";
pub const LIB: &str = "librustbox_phone.so";
pub const APK: &str = "rustbox-phone.apk";

/// The offered files; the manifest is read again whenever it changes.
pub struct PhoneAppFiles {
    dir: PathBuf,
    seen: Mutex<Option<(SystemTime, Option<PhoneApp>)>>,
}

impl PhoneAppFiles {
    /// `dir`, else `RUSTBOX_PHONE_DIR`, else the folder `phone` next to the program.
    pub fn new(dir: Option<PathBuf>) -> PhoneAppFiles {
        let dir = dir
            .or_else(|| std::env::var_os("RUSTBOX_PHONE_DIR").map(PathBuf::from))
            .or_else(|| Some(std::env::current_exe().ok()?.parent()?.join("phone")))
            .unwrap_or_default();
        PhoneAppFiles {
            dir,
            seen: Mutex::default(),
        }
    }

    /// What is on offer right now.
    pub fn current(&self) -> Option<PhoneApp> {
        let changed = std::fs::metadata(self.dir.join(MANIFEST))
            .and_then(|m| m.modified())
            .ok();
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let Some(changed) = changed else {
            *seen = None;
            return None;
        };
        if seen.as_ref().is_none_or(|(t, _)| *t != changed) {
            *seen = Some((changed, self.read()));
        }
        seen.as_ref().and_then(|(_, app)| app.clone())
    }

    fn read(&self) -> Option<PhoneApp> {
        let text = std::fs::read(self.dir.join(MANIFEST)).ok()?;
        let app: PhoneApp = serde_json::from_slice(&text).ok()?;
        let size = |name: &str| std::fs::metadata(self.dir.join(name)).map(|m| m.len()).ok();
        (size(LIB) == Some(app.lib_size) && size(APK) == Some(app.apk_size)).then_some(app)
    }
}

/// The file when it is exactly the announced one: a half copied build is never handed out.
fn checked(path: &Path, sha256: &str) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    hex::encode(Sha256::digest(&bytes))
        .eq_ignore_ascii_case(sha256)
        .then_some(bytes)
}

pub fn routes() -> Router<Arc<Hub>> {
    Router::new()
        .route(
            "/api/phone-app/lib",
            get(|s: AxState<Arc<Hub>>| serve(s, LIB)),
        )
        .route(
            "/api/phone-app/apk",
            get(|s: AxState<Arc<Hub>>| serve(s, APK)),
        )
}

async fn serve(AxState(h): AxState<Arc<Hub>>, name: &'static str) -> Response {
    let read = tokio::task::spawn_blocking(move || {
        let app = h.phone_app.current()?;
        let sha = if name == LIB {
            &app.lib_sha256
        } else {
            &app.apk_sha256
        };
        checked(&h.phone_app.dir.join(name), sha)
    });
    match read.await {
        Ok(Some(bytes)) => (
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            )],
            bytes,
        )
            .into_response(),
        _ => ApiError::new(
            StatusCode::NOT_FOUND,
            "this agent has no phone app to hand out",
        )
        .into_response(),
    }
}
