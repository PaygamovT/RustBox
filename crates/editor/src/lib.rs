//! rustbox-editor: the browser-based layout editor / settings UI.
//!
//! The assets are embedded in the binary. The desktop agent merges [`router`] into its
//! local (loopback) listener; the page talks to the agent API on the same origin.

use axum::{
    extract::Path,
    http::{header, HeaderValue, StatusCode},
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
/// Embedded plugin manager and notification mute list (`/plugins`).
pub const PLUGINS_HTML: &str = include_str!("../assets/plugins.html");
/// Embedded `i18n.js` (translation lookup, tables come from the protocol crate).
pub const I18N_JS: &str = include_str!("../assets/i18n.js");
/// Embedded `settings.js` (the settings dialog: appearance, phones, Wi-Fi, secrets, import/export).
pub const SETTINGS_JS: &str = include_str!("../assets/settings.js");
/// Embedded `live.js` (the preview drawn by the phone's own program).
pub const LIVE_JS: &str = include_str!("../assets/live.js");
/// The page around that program, see `assets/panel/panel.js`.
pub const PANEL_HTML: &str = include_str!("../assets/panel/index.html");
pub const PANEL_JS: &str = include_str!("../assets/panel/panel.js");
/// WebGL for Rust programs, from miniquad.
pub const PANEL_GL_JS: &str = include_str!("../assets/panel/gl.js");
/// Embedded `style.css`.
pub const STYLE_CSS: &str = include_str!("../assets/style.css");

include!(concat!(env!("OUT_DIR"), "/widget_files.rs"));
// `PANEL_WASM_GZ`: the program, when tools/build-panel was run before this build
include!(concat!(env!("OUT_DIR"), "/panel_file.rs"));

/// URL prefix of the per-group preview modules.
pub const WIDGETS_URL: &str = "/editor/widgets/";

/// JSON list of module URLs (`["/editor/widgets/core.js", ...]`) that `app.js` imports.
pub fn widget_index() -> String {
    let urls: Vec<String> = WIDGET_FILES
        .iter()
        .map(|(n, _)| format!("{WIDGETS_URL}{n}"))
        .collect();
    serde_json::to_string(&urls).unwrap_or_else(|_| "[]".into())
}

/// `index.json` (`[{code, name, rtl}]`) or `<code>.json` of the shared translation tables.
async fn locale_file(Path(file): Path<String>) -> Response {
    if file == "index.json" {
        let list: Vec<serde_json::Value> = rustbox_protocol::locale::language_list()
            .into_iter()
            .map(|(code, name, rtl)| serde_json::json!({ "code": code, "name": name, "rtl": rtl }))
            .collect();
        return asset(
            "application/json",
            serde_json::to_string(&list).unwrap_or_default(),
        );
    }
    let code = file.strip_suffix(".json").unwrap_or("");
    match rustbox_protocol::locale::json(code) {
        Some(body) => asset("application/json; charset=utf-8", body),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// The panel for the preview: `index.html`, two scripts and the program.
async fn panel_file(Path(file): Path<String>) -> Response {
    match file.as_str() {
        "gl.js" => asset("text/javascript; charset=utf-8", PANEL_GL_JS),
        "panel.js" => asset("text/javascript; charset=utf-8", PANEL_JS),
        "panel.wasm" => match PANEL_WASM_GZ {
            Some(body) => {
                let mut r = asset("application/wasm", body);
                let gzip = HeaderValue::from_static("gzip");
                r.headers_mut().insert(header::CONTENT_ENCODING, gzip);
                r
            }
            None => StatusCode::NOT_FOUND.into_response(),
        },
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn widget_file(Path(file): Path<String>) -> Response {
    if file == "index.json" {
        return asset("application/json", widget_index());
    }
    match WIDGET_FILES.iter().find(|(n, _)| *n == file) {
        Some((_, body)) => asset("text/javascript; charset=utf-8", *body),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn asset(content_type: &'static str, body: impl IntoResponse) -> Response {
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

/// Router serving the editor at `/`, `/editor/app.js`, `/editor/style.css`, the helper
/// modules `/editor/model.js` and `/editor/render.js`, and every embedded preview module under
/// `/editor/widgets/` plus the generated `/editor/widgets/index.json`.
pub fn router() -> Router {
    Router::new()
        .route(
            "/",
            get(|| async { asset("text/html; charset=utf-8", INDEX_HTML) }),
        )
        .route(
            "/plugins",
            get(|| async { asset("text/html; charset=utf-8", PLUGINS_HTML) }),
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
            "/editor/i18n.js",
            get(|| async { asset("text/javascript; charset=utf-8", I18N_JS) }),
        )
        .route(
            "/editor/catalogue_ru.json",
            get(|| async {
                asset(
                    "application/json; charset=utf-8",
                    rustbox_protocol::catalogue_ru::JSON,
                )
            }),
        )
        .route(
            "/editor/settings.js",
            get(|| async { asset("text/javascript; charset=utf-8", SETTINGS_JS) }),
        )
        .route("/editor/locales/{file}", get(locale_file))
        .route(
            "/editor/style.css",
            get(|| async { asset("text/css; charset=utf-8", STYLE_CSS) }),
        )
        .route(
            "/editor/live.js",
            get(|| async { asset("text/javascript; charset=utf-8", LIVE_JS) }),
        )
        .route(
            "/editor/panel/",
            get(|| async { asset("text/html; charset=utf-8", PANEL_HTML) }),
        )
        .route("/editor/panel/{file}", get(panel_file))
        .route("/editor/widgets/{file}", get(widget_file))
}

pub mod mock;
pub mod widget_assets;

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
            ("/editor/catalogue_ru.json", "application/json"),
            ("/editor/style.css", "text/css"),
            ("/editor/live.js", "text/javascript"),
            ("/editor/panel/", "text/html"),
            ("/editor/panel/gl.js", "text/javascript"),
            ("/editor/panel/panel.js", "text/javascript"),
        ] {
            let (status, got_ct, cc, body) = get_path(path).await;
            assert_eq!(status, 200, "{path}");
            assert!(got_ct.starts_with(ct), "{path}: {got_ct}");
            assert!(cc.contains("no-cache"), "{path}");
            assert!(!body.is_empty(), "{path}");
        }
    }

    #[tokio::test]
    async fn widget_modules_and_generated_index() {
        let (status, ct, cc, body) = get_path("/editor/widgets/index.json").await;
        assert_eq!(status, 200);
        assert!(ct.starts_with("application/json") && cc.contains("no-cache"));
        let urls: Vec<String> = serde_json::from_str(&body).unwrap();
        assert!(
            urls.contains(&"/editor/widgets/core.js".to_string()),
            "{urls:?}"
        );
        assert_eq!(body, widget_index());
        // every listed module is served as no-cache JavaScript
        for u in &urls {
            let (status, ct, cc, body) = get_path(u).await;
            assert_eq!(status, 200, "{u}");
            assert!(
                ct.starts_with("text/javascript") && cc.contains("no-cache"),
                "{u}"
            );
            assert!(body.contains("registerPreview"), "{u}");
        }
        // every embedded file is listed; non-modules and unknown names are not served
        assert_eq!(urls.len(), WIDGET_FILES.len());
        assert_eq!(get_path("/editor/widgets/README.md").await.0, 404);
        assert_eq!(get_path("/editor/widgets/nope.js").await.0, 404);
    }

    #[test]
    fn core_previews_cover_the_builtin_widgets() {
        let core = WIDGET_FILES
            .iter()
            .find(|(n, _)| *n == "core.js")
            .unwrap()
            .1;
        for t in [
            "clock",
            "stat",
            "gauge",
            "chart",
            "meters",
            "net",
            "ping",
            "demo-counter",
        ] {
            assert!(core.contains(&format!("registerPreview('{t}'")), "{t}");
        }
    }

    #[tokio::test]
    async fn index_references_assets() {
        let (_, _, _, body) = get_path("/").await;
        assert!(body.contains("/editor/app.js") && body.contains("/editor/style.css"));
    }

    /// The panel program is optional: with it the browser gets it compressed, without it the
    /// editor falls back to its own drawing.
    #[tokio::test]
    async fn panel_program_when_it_was_built() {
        let res = router()
            .oneshot(
                Request::get("/editor/panel/panel.wasm")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let header = |n| res.headers().get(n).cloned();
        match PANEL_WASM_GZ {
            None => assert_eq!(res.status(), 404),
            Some(gz) => {
                assert_eq!(gz[..2], [0x1f, 0x8b], "gzip");
                assert_eq!(header(header::CONTENT_ENCODING).unwrap(), "gzip");
                assert_eq!(header(header::CONTENT_TYPE).unwrap(), "application/wasm");
            }
        }
    }

    #[tokio::test]
    async fn unknown_path_is_404() {
        let (status, ..) = get_path("/nope").await;
        assert_eq!(status, 404);
    }
}
