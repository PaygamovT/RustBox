//! MCP over HTTP: off without a key, closed to requests without it, nothing but `/mcp`.

use std::sync::Arc;

use rustbox_agent::server::{mcp_http, start, AgentOptions};
use rustbox_agent::stats::SystemStats;
use serde_json::{json, Value};

fn options(dir: &std::path::Path) -> AgentOptions {
    let mut o = AgentOptions::new(dir);
    (o.local_port, o.usb_port, o.lan_port, o.mcp_port) = (0, 0, 0, 0);
    o
}

#[tokio::test(flavor = "multi_thread")]
async fn door_needs_a_key_and_serves_only_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let off = start(options(dir.path()), Arc::new(SystemStats::new()))
        .await
        .unwrap();
    assert!(off.mcp_addr.is_none());
    off.shutdown().await;

    let key = mcp_http::key_or_new(dir.path()).unwrap();
    assert_eq!(mcp_http::key_or_new(dir.path()).unwrap(), key);
    let agent = start(options(dir.path()), Arc::new(SystemStats::new()))
        .await
        .unwrap();
    let base = format!("http://{}", agent.mcp_addr.unwrap());
    let http = reqwest::Client::new();
    let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "add_task", "arguments": {"title": "From afar"}}});

    let url = format!("{base}/mcp");
    for wrong in [None, Some("Bearer nope"), Some("")] {
        let mut r = http.post(&url).body(call.to_string());
        if let Some(w) = wrong {
            r = r.header("Authorization", w);
        }
        assert_eq!(r.send().await.unwrap().status(), 401);
    }
    let ok = http
        .post(&url)
        .bearer_auth(&key)
        .body(call.to_string())
        .send()
        .await
        .unwrap();
    let reply: Value = ok.json().await.unwrap();
    assert_eq!(reply["result"]["isError"], false);
    assert!(reply.to_string().contains("From afar"));

    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let r = http
        .post(&url)
        .header("X-API-Key", &key)
        .body(note.to_string());
    assert_eq!(r.send().await.unwrap().status(), 202);

    for other in ["/", "/api/config", "/api/tasks", "/api/action"] {
        let r = http.get(format!("{base}{other}")).bearer_auth(&key);
        assert_eq!(r.send().await.unwrap().status(), 404, "{other}");
    }
    agent.shutdown().await;
}
