//! Fake local servers and a provider context for the tests (no real network).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

use crate::platform::{HttpClient, MemSecretStore, ProviderCtx, WidgetDataStore};
use crate::server::ManualClock;

pub struct Req {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Req {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

pub struct Resp {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

pub fn json(v: serde_json::Value) -> Resp {
    Resp { status: 200, content_type: "application/json", body: v.to_string().into_bytes() }
}

pub fn status(code: u16) -> Resp {
    Resp { status: code, content_type: "text/plain", body: Vec::new() }
}

fn read_request(s: &mut std::net::TcpStream) -> Option<Req> {
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    let head_end = loop {
        let n = s.read(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(p) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
    };
    let head = String::from_utf8_lossy(&data[..head_end]).to_string();
    let mut lines = head.lines();
    let first = lines.next()?;
    let mut it = first.split_whitespace();
    let method = it.next()?.to_string();
    let path = it.next()?.to_string();
    let headers: Vec<(String, String)> =
        lines.filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))).collect();
    let want = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = data[head_end + 4..].to_vec();
    while body.len() < want {
        let n = s.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&buf[..n]);
    }
    Some(Req { method, path, headers, body: String::from_utf8_lossy(&body).into_owned() })
}

/// Serve HTTP on 127.0.0.1 until the process ends. Returns `http://127.0.0.1:port`.
pub fn serve(route: impl Fn(&Req) -> Resp + Send + Sync + 'static) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let route = Arc::new(route);
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { break };
            let route = route.clone();
            std::thread::spawn(move || {
                let Some(req) = read_request(&mut s) else { return };
                let r = route(&req);
                let head = format!(
                    "HTTP/1.1 {} X\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    r.status,
                    r.content_type,
                    r.body.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&r.body);
            });
        }
    });
    format!("http://{addr}")
}

pub fn ctx(dir: &std::path::Path, secrets: Arc<MemSecretStore>) -> ProviderCtx {
    ProviderCtx {
        secrets,
        data_dir: dir.into(),
        widget_data: Arc::new(WidgetDataStore::open(dir).unwrap()),
        http: HttpClient::default(),
        clock: Arc::new(ManualClock::new(1_800_000_000_000)),
    }
}

pub fn widget(kind: &str, options: serde_json::Value) -> rustbox_protocol::Widget {
    rustbox_protocol::Widget {
        id: "w1".into(),
        kind: kind.into(),
        x: 0,
        y: 0,
        w: 4,
        h: 3,
        options: options.as_object().cloned().unwrap_or_default(),
    }
}

/// A tiny JPEG for camera/poster tests.
pub fn jpeg(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 256) as u8, (y % 256) as u8, 120]));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg)
        .unwrap();
    out
}
