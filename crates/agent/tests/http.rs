mod common;

use common::*;
use reqwest::StatusCode;
use rustbox_protocol::{Config, Info, SseEvent, SseParser, State, KEY_HEADER};

#[tokio::test]
async fn info_and_misc_routes() {
    let h = Harness::new(false).await;
    let info: Info = h
        .http
        .get(h.local("/api/info"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(info.pc, "TEST-PC");
    assert_eq!(info.usb_port, h.agent.usb_addr.port());
    assert_eq!(info.config_rev, 1);

    let t: serde_json::Value = h
        .http
        .get(h.local("/api/latency"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(t["t"], 1_700_000_000_000u64);
    let tpl: Vec<rustbox_protocol::Template> = h
        .http
        .get(h.local("/api/templates"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!tpl.is_empty());
    let w: Vec<rustbox_protocol::WidgetDef> = h
        .http
        .get(h.local("/api/widgets"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!w.is_empty());
    let root = h.http.get(h.local("/")).send().await.unwrap();
    assert_eq!(root.status(), StatusCode::OK);
    assert!(root.text().await.unwrap().contains("RustBox"));
    h.agent.shutdown().await;
}

#[tokio::test]
async fn state_returns_304_for_current_ev() {
    let h = Harness::new(false).await;
    let r = h.http.get(h.local("/api/state")).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let s: State = r.json().await.unwrap();
    assert!(s.ev >= 1);
    assert!(s.t > 0);
    let r = h
        .http
        .get(h.local(&format!("/api/state?ev={}", s.ev)))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_MODIFIED);
    let r = h
        .http
        .get(h.local(&format!("/api/state?ev={}", s.ev + 100)))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    h.agent.shutdown().await;
}

async fn read_events(resp: reqwest::Response, want: usize) -> Vec<SseEvent> {
    let mut resp = resp;
    let mut p = SseParser::new();
    let mut out = Vec::new();
    while out.len() < want {
        let chunk = tokio::time::timeout(std::time::Duration::from_secs(5), resp.chunk())
            .await
            .expect("sse stalled")
            .unwrap()
            .expect("stream ended");
        for raw in p.push(std::str::from_utf8(&chunk).unwrap()) {
            out.push(raw.parse().unwrap());
        }
    }
    out
}

#[tokio::test]
async fn sse_hello_config_stats_and_config_push() {
    let h = Harness::new(false).await;
    let resp = h.http.get(h.local("/api/stream")).send().await.unwrap();
    assert_eq!(resp.headers()["content-type"], "text/event-stream");
    let evs = read_events(resp, 6).await;
    assert!(matches!(&evs[0], SseEvent::Hello(i) if i.pc == "TEST-PC"));
    assert!(matches!(&evs[1], SseEvent::Config(c) if c.config_rev == 1));
    // the always-on `attention` feed may arrive before the first stats frame
    assert!(evs
        .iter()
        .any(|e| matches!(e, SseEvent::Stats(s) if s.ev >= 1)));
    h.agent.shutdown().await;
}

#[tokio::test]
async fn sse_receives_config_and_page_events() {
    let h = Harness::new(false).await;
    let mut resp = h.http.get(h.local("/api/stream")).send().await.unwrap();
    let mut p = SseParser::new();
    let mut seen = Vec::new();
    // drain hello/config/stats first
    while seen.len() < 3 {
        let c = resp.chunk().await.unwrap().unwrap();
        seen.extend(p.push(std::str::from_utf8(&c).unwrap()));
    }
    let mut cfg: Config = h
        .http
        .get(h.local("/api/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    cfg.ping_host = "9.9.9.9".into();
    let r = h
        .http
        .put(h.local("/api/config"))
        .json(&cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    h.agent.send_page("home");
    let mut got_cfg = false;
    let mut got_page = false;
    while !(got_cfg && got_page) {
        let c = tokio::time::timeout(std::time::Duration::from_secs(5), resp.chunk())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        for raw in p.push(std::str::from_utf8(&c).unwrap()) {
            match raw.parse().unwrap() {
                SseEvent::Config(c) => {
                    assert_eq!(c.config_rev, 2);
                    assert_eq!(c.ping_host, "9.9.9.9");
                    got_cfg = true;
                }
                SseEvent::Page(pg) => {
                    assert_eq!(pg.page, "home");
                    got_page = true;
                }
                _ => {}
            }
        }
    }
    h.agent.shutdown().await;
}

#[tokio::test]
async fn sampler_runs_only_with_clients() {
    let h = Harness::new(false).await;
    sleep_ms(1500).await;
    assert_eq!(h.stats.calls(), 0, "no sampling without clients");

    let resp = h.http.get(h.local("/api/stream")).send().await.unwrap();
    let _ = read_events(resp, 3).await; // dropped at end of call: client disconnects
                                        // (the response is consumed by read_events and dropped on return)
    sleep_ms(1800).await;
    assert_eq!(h.agent.sse_clients(), 0);
    let settled = h.stats.calls();
    assert!(settled >= 1);
    sleep_ms(2500).await;
    assert_eq!(
        h.stats.calls(),
        settled,
        "sampler paused after last client left"
    );

    // and it resumes at ~1 Hz with a client
    let resp = h.http.get(h.local("/api/stream")).send().await.unwrap();
    let _ = read_events(resp, 3).await;
    h.agent.shutdown().await;
}

#[tokio::test]
async fn usb_listener_requires_key() {
    let h = Harness::new(false).await;
    let r = h.http.get(h.usb("/api/info")).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    let r = h
        .http
        .get(h.usb("/api/info"))
        .header(KEY_HEADER, "00".repeat(32))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);

    // USB handshake: no key needed, mints one.
    let key = h.usb_key().await;
    assert_eq!(key.len(), 64);
    let r = h
        .http
        .get(h.usb("/api/info"))
        .header(KEY_HEADER, &key)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let r = h
        .http
        .get(h.usb("/api/stream"))
        .header(KEY_HEADER, &key)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);

    // local-only routes: 403 even with a key
    for (m, p) in [
        ("PUT", "/api/config"),
        ("POST", "/api/pair/start"),
        ("GET", "/api/pair/status"),
        ("GET", "/api/draft-feed/demo"),
        ("GET", "/"),
    ] {
        let r = h
            .http
            .request(m.parse().unwrap(), h.usb(p))
            .header(KEY_HEADER, &key)
            .json(&Config::default())
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::FORBIDDEN, "{m} {p}");
    }
    // the key survives a restart (only its hash is on disk)
    let raw = std::fs::read_to_string(h.dir.path().join("agent.json")).unwrap();
    assert!(!raw.contains(&key));
    h.agent.shutdown().await;
}

#[tokio::test]
async fn config_put_validation_and_persistence() {
    let h = Harness::new(false).await;
    let key = h.usb_key().await;
    let mut cfg: Config = h
        .http
        .get(h.local("/api/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    // invalid: widget outside the grid
    let mut bad = cfg.clone();
    bad.pages[0].widgets[0].x = 99;
    let r = h
        .http
        .put(h.local("/api/config"))
        .json(&bad)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    let body: serde_json::Value = r.json().await.unwrap();
    assert!(body["error"].as_str().unwrap().contains("grid"));
    // malformed JSON
    let r = h
        .http
        .put(h.local("/api/config"))
        .body("{nope")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);

    // valid, from USB: forbidden
    let r = h
        .http
        .put(h.usb("/api/config"))
        .header(KEY_HEADER, &key)
        .json(&cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN);

    cfg.ping_host = "8.8.8.8".into();
    cfg.config_rev = 777; // ignored: the agent owns the revision
    let r = h
        .http
        .put(h.local("/api/config"))
        .json(&cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let stored: Config = r.json().await.unwrap();
    assert_eq!(stored.config_rev, 2);
    let info: Info = h
        .http
        .get(h.local("/api/info"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(info.config_rev, 2);
    let on_disk: Config =
        serde_json::from_slice(&std::fs::read(h.dir.path().join("config.json")).unwrap()).unwrap();
    assert_eq!(on_disk, stored);
    h.agent.shutdown().await;
}

#[tokio::test]
async fn config_survives_restart() {
    let h = Harness::new(false).await;
    let mut cfg = h.agent.config();
    cfg.ping_host = "example.org".into();
    h.http
        .put(h.local("/api/config"))
        .json(&cfg)
        .send()
        .await
        .unwrap();
    let dir = h.dir.path().to_path_buf();
    let fp = h.agent.fingerprint.clone();
    h.agent.shutdown().await;

    let mut o = rustbox_agent::server::AgentOptions::new(&dir);
    o.local_port = 0;
    o.usb_port = 0;
    let a = rustbox_agent::server::start(
        o,
        std::sync::Arc::new(rustbox_agent::server::FakeStats::new()),
    )
    .await
    .unwrap();
    assert_eq!(a.config().ping_host, "example.org");
    assert_eq!(a.fingerprint, fp, "certificate is persisted");
    a.shutdown().await;
}

// ---- phone audio ---------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn voice_upgrade_needs_a_key_and_answers_pings() {
    use rustbox_protocol::voice::{encode_frame, kind, FrameDecoder, VOICE_PATH, VOICE_UPGRADE};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let a = Harness::new(false).await;
    let ask = |key: String| {
        let addr = a.agent.usb_addr;
        async move {
            let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
            let head = format!("GET {VOICE_PATH} HTTP/1.1\r\nHost: {addr}\r\nConnection: Upgrade\r\nUpgrade: {VOICE_UPGRADE}\r\nX-RustBox-Key: {key}\r\n\r\n");
            s.write_all(head.as_bytes()).await.unwrap();
            let mut got = Vec::new();
            while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                let b = s.read_u8().await.unwrap();
                got.push(b);
            }
            (String::from_utf8(got).unwrap(), s)
        }
    };
    let (head, _) = ask("nope".into()).await;
    assert!(head.starts_with("HTTP/1.1 401"), "{head}");
    let (head, mut s) = ask(a.usb_key().await).await;
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    s.write_all(&encode_frame(kind::PING, b"abc"))
        .await
        .unwrap();
    let (mut d, mut frames, mut buf) = (FrameDecoder::default(), Vec::new(), [0u8; 512]);
    while frames.len() < 2 {
        let n = s.read(&mut buf).await.unwrap();
        assert!(n > 0);
        frames.extend(d.push(&buf[..n]));
    }
    assert_eq!(frames[0], (kind::PONG, b"abc".to_vec()));
    assert_eq!(frames[1].0, kind::STATUS);
}

/// The local listener has no key, so a website in this PC's browser must not get through to it.
#[tokio::test]
async fn websites_have_no_access() {
    let h = Harness::new(false).await;
    let host = h.agent.local_addr.to_string();
    let own = format!("http://{host}");
    let localhost = format!("localhost:{}", h.agent.local_addr.port());
    let status = |url: String, method: &'static str, headers: Vec<(&'static str, String)>| {
        let mut r = h.http.request(method.parse().unwrap(), url);
        for (k, v) in headers {
            r = r.header(k, v);
        }
        async move { r.send().await.unwrap().status().as_u16() }
    };
    let own_headers = vec![("origin", own), ("sec-fetch-site", "same-origin".into())];
    assert_eq!(
        status(h.local("/api/config"), "GET", own_headers).await,
        200
    );
    let by_name = vec![("host", localhost)];
    assert_eq!(status(h.local("/api/config"), "GET", by_name).await, 200);

    let evil = || vec![("origin", "https://evil.example".to_string())];
    assert_eq!(status(h.local("/api/action"), "POST", evil()).await, 403);
    assert_eq!(status(h.local("/api/push/x"), "POST", evil()).await, 403);
    let sandbox = vec![("origin", "null".to_string())];
    assert_eq!(status(h.local("/api/notify"), "POST", sandbox).await, 403);
    // a name that points at 127.0.0.1 makes the page and the agent look like one origin
    let rebound = || {
        let name = format!("evil.example:{}", h.agent.local_addr.port());
        vec![("origin", format!("http://{name}")), ("host", name)]
    };
    assert_eq!(status(h.local("/api/config"), "GET", rebound()).await, 403);
    assert_eq!(status(h.usb("/api/pair"), "GET", rebound()).await, 403);
    let image = || vec![("sec-fetch-site", "cross-site".to_string())];
    assert_eq!(status(h.usb("/api/pair"), "GET", image()).await, 403);
    assert_eq!(status(h.local("/api/state"), "GET", image()).await, 403);
    // but a link to the editor works
    assert_eq!(status(h.local("/"), "GET", image()).await, 200);
}
