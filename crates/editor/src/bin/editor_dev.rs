//! Dev server: the editor plus an in-memory mock of the agent API on 127.0.0.1:8765.
//! Usage: `cargo run -p rustbox-editor --bin editor_dev [addr]`

use rustbox_editor::mock::{api_router, Mock};

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let addr = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "127.0.0.1:8765".into());
    let app = rustbox_editor::router().merge(api_router(Mock::default()));
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    println!("editor_dev (mock agent) listening on http://{addr}/");
    axum::serve(listener, app).await
}
