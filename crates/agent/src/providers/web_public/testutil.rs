//! Test helpers: a fake HTTP server and a provider context.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

use crate::platform::{HttpClient, MemSecretStore, ProviderCtx, WidgetDataStore};
use crate::server::ManualClock;

/// Serves `route(path_and_query, headers) -> (status, content_type, body)` on 127.0.0.1 until the
/// process ends. Returns the base URL (no trailing slash).
pub fn serve(route: impl Fn(&str, &str) -> (u16, &'static str, Vec<u8>) + Send + Sync + 'static) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let route = Arc::new(route);
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { break };
            let route = route.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (status, ct, body) = route(&path, &req);
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&body);
            });
        }
    });
    format!("http://{addr}")
}

pub fn ctx(dir: &std::path::Path) -> ProviderCtx {
    ProviderCtx {
        secrets: Arc::new(MemSecretStore::new()),
        data_dir: dir.into(),
        widget_data: Arc::new(WidgetDataStore::open(dir).unwrap()),
        http: HttpClient::default(),
        clock: Arc::new(ManualClock::new(1_700_000_000_000)),
    }
}
