//! Dev server: the editor plus an in-memory mock of the agent API on 127.0.0.1:8765.
//! Usage: `cargo run -p rustbox-editor --bin editor_dev [addr]`
//! `EDITOR_DEV_KINDS=1` adds a hidden `kinds-demo` widget exercising every option kind
//! (open the editor with `?dev=1`).

use rustbox_editor::mock::{api_router, Mock};
use rustbox_protocol::{Config, WidgetDef};

fn extra_defs() -> Vec<WidgetDef> {
    if std::env::var_os("EDITOR_DEV_KINDS").is_some() {
        serde_json::from_str(include_str!("../../dev/kinds-demo.json")).expect("kinds-demo.json")
    } else {
        Vec::new()
    }
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let addr = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "127.0.0.1:8765".into());
    let app = rustbox_editor::router().merge(api_router(Mock::with_extra_defs(
        Config::default(),
        extra_defs(),
    )));
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    println!("editor_dev (mock agent) listening on http://{addr}/");
    axum::serve(listener, app).await
}
