//! rustbox-editor: the browser-based layout editor / settings UI.
//!
//! The assets are embedded in the binary. The desktop agent merges [`router`] into its
//! local (loopback) listener; the page talks to the agent API on the same origin.

use axum::{
    http::{header, HeaderValue},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};

/// Embedded `index.html`.
pub const INDEX_HTML: &str = include_str!("../assets/index.html");
/// Embedded `app.js` (entry ES module).
pub const APP_JS: &str = include_str!("../assets/app.js");
/// Embedded `model.js` (pure layout helpers, mirrors protocol validation).
pub const MODEL_JS: &str = include_str!("../assets/model.js");
/// Embedded `render.js` (live-preview widget renderers).
pub const RENDER_JS: &str = include_str!("../assets/render.js");
/// Embedded `style.css`.
pub const STYLE_CSS: &str = include_str!("../assets/style.css");

fn asset(content_type: &'static str, body: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("no-cache, no-store, must-revalidate"),
            ),
        ],
        body,
    )
        .into_response()
}

/// Router serving the editor at `/`, `/editor/app.js`, `/editor/style.css` and the helper
/// modules `/editor/model.js` and `/editor/render.js`.
pub fn router() -> Router {
    Router::new()
        .route(
            "/",
            get(|| async { asset("text/html; charset=utf-8", INDEX_HTML) }),
        )
        .route(
            "/editor/app.js",
            get(|| async { asset("text/javascript; charset=utf-8", APP_JS) }),
        )
        .route(
            "/editor/model.js",
            get(|| async { asset("text/javascript; charset=utf-8", MODEL_JS) }),
        )
        .route(
            "/editor/render.js",
            get(|| async { asset("text/javascript; charset=utf-8", RENDER_JS) }),
        )
        .route(
            "/editor/style.css",
            get(|| async { asset("text/css; charset=utf-8", STYLE_CSS) }),
        )
}

pub mod mock;

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    async fn get_path(path: &str) -> (u16, String, String, String) {
        let res = router()
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = res.status().as_u16();
        let h = |n: header::HeaderName| {
            res.headers()
                .get(n)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string()
        };
        let ct = h(header::CONTENT_TYPE);
        let cc = h(header::CACHE_CONTROL);
        let body = res.into_body().collect().await.unwrap().to_bytes();
        (status, ct, cc, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn serves_assets_with_types_and_no_cache() {
        for (path, ct) in [
            ("/", "text/html"),
            ("/editor/app.js", "text/javascript"),
            ("/editor/model.js", "text/javascript"),
            ("/editor/render.js", "text/javascript"),
            ("/editor/style.css", "text/css"),
        ] {
            let (status, got_ct, cc, body) = get_path(path).await;
            assert_eq!(status, 200, "{path}");
            assert!(got_ct.starts_with(ct), "{path}: {got_ct}");
            assert!(cc.contains("no-cache"), "{path}");
            assert!(!body.is_empty(), "{path}");
        }
    }

    #[tokio::test]
    async fn index_references_assets() {
        let (_, _, _, body) = get_path("/").await;
        assert!(body.contains("/editor/app.js") && body.contains("/editor/style.css"));
    }

    #[tokio::test]
    async fn unknown_path_is_404() {
        let (status, ..) = get_path("/nope").await;
        assert_eq!(status, 404);
    }
}
