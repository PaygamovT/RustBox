//! The "system" widget group end to end against an in-process agent: feeds appear for the widgets of
//! the saved config, the kill / Docker / computer-time actions are guarded.

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

use common::*;
use rustbox_protocol::{Config, FeedEvent, Page, Widget};
use serde_json::{json, Value};

fn widget(id: &str, kind: &str, x: u32, y: u32, options: Value) -> Widget {
    Widget {
        id: id.into(),
        kind: kind.into(),
        x,
        y,
        w: 3,
        h: 2,
        options: options.as_object().cloned().unwrap_or_default(),
    }
}

async fn save(h: &Harness, widgets: Vec<Widget>) {
    let mut cfg: Config = h.agent.config();
    cfg.pages = vec![Page {
        id: "home".into(),
        title: "Home".into(),
        widgets,
        ..Page::default()
    }];
    let r = h
        .http
        .put(h.local("/api/config"))
        .json(&cfg)
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success(), "{}", r.text().await.unwrap());
}

async fn act(h: &Harness, widget: &str, action: &str, args: Value) -> Value {
    let r = h
        .http
        .post(h.local("/api/action"))
        .json(&json!({"page": "home", "widget": widget, "action": action, "args": args}))
        .send()
        .await
        .unwrap();
    r.json().await.unwrap_or(Value::Null)
}

/// Waits (polling `/api/feed/<id>`) until the feed has a successful event.
async fn feed(h: &Harness, id: &str) -> FeedEvent {
    for _ in 0..80 {
        let r = h
            .http
            .get(h.local(&format!("/api/feed/{id}")))
            .send()
            .await
            .unwrap();
        if r.status().is_success() {
            let e: FeedEvent = r.json().await.unwrap();
            if e.ok {
                return e;
            }
        }
        sleep_ms(100).await;
    }
    panic!("feed {id} never arrived");
}

/// Keeps a stream open so the feed hub samples (feeds only run while someone is attached).
async fn attach(h: &Harness) -> reqwest::Response {
    h.http.get(h.local("/api/stream")).send().await.unwrap()
}

#[tokio::test]
async fn feeds_and_guarded_kill() {
    let h = Harness::new(false).await;
    save(
        &h,
        vec![
            widget("x", "stat", 0, 0, json!({"metric": "gpu"})),
            widget("p", "processes", 3, 0, json!({})),
            widget("q", "processes", 6, 0, json!({"allowKill": false})),
            widget("t", "topprocs", 0, 2, json!({})),
            widget("b", "batteries", 3, 2, json!({})),
            widget("c", "computer-time", 6, 2, json!({})),
        ],
    )
    .await;
    let _stream = attach(&h).await;

    let x = feed(&h, "sys-x").await;
    assert!(x.data["gpus"].is_array());
    assert!(x.data["hist"].is_object());
    let procs = feed(&h, "sys-procs").await;
    let groups = procs.data["groups"].as_array().unwrap();
    assert!(!groups.is_empty());
    assert!(procs.data["total"].as_u64().unwrap() > 10);
    assert!(feed(&h, "sys-battery").await.data["devices"].is_array());
    let ct = feed(&h, "sys-ctime").await;
    if cfg!(windows) {
        assert_eq!(ct.data["enabled"], false);
    }

    // refusals: unknown process, widget that may not kill, widget type that never can
    let a = act(
        &h,
        "p",
        "sys.kill",
        json!({"pid": 4_000_000_000u64, "start": 1}),
    )
    .await;
    assert_eq!(a["ok"], false, "{a}");
    let a = act(&h, "q", "sys.kill", json!({"pid": 1, "start": 1})).await;
    assert!(
        a["error"].as_str().unwrap_or("").contains("not allowed"),
        "{a}"
    );
    let a = act(&h, "t", "sys.kill", json!({"pid": 1, "start": 1})).await;
    assert_eq!(a["ok"], false);
    // the agent's own process, even with its true start time: not in the list or refused
    let own = std::process::id();
    let a = act(&h, "p", "sys.kill", json!({"pid": own, "start": 1})).await;
    assert_eq!(a["ok"], false);

    // computer time can be switched on (Windows) and shows in the feed
    let a = act(&h, "c", "sys.ctime", json!({"enable": true})).await;
    assert_eq!(a["ok"], true, "{a}");
    let dir = h.dir.path().join("computer-time.json");
    assert!(dir.exists());
    assert_eq!(
        serde_json::from_slice::<Value>(&std::fs::read(dir).unwrap()).unwrap()["enabled"],
        true
    );
    h.agent.shutdown().await;
}

/// Minimal fake Docker engine on loopback; records the request lines.
fn fake_engine() -> (String, std::sync::mpsc::Receiver<String>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { break };
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let line = String::from_utf8_lossy(&buf[..n])
                .lines()
                .next()
                .unwrap_or("")
                .to_string();
            let _ = tx.send(line.clone());
            let json_reply =
                |b: &str| format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{b}", b.len());
            let reply = if line.starts_with("GET /containers/json") {
                json_reply(
                    r#"[{"Id":"aaaaaaaaaaaa1111","Names":["/web"],"Image":"nginx","State":"running","Status":"Up 1 hour","Labels":{}}]"#,
                )
            } else if line.contains("/stats") {
                json_reply(
                    r#"{"cpu_stats":{"cpu_usage":{"total_usage":10},"system_cpu_usage":100,"online_cpus":1},"memory_stats":{"usage":1048576}}"#,
                )
            } else if line.starts_with("POST ") {
                "HTTP/1.1 204 No Content\r\n\r\n".to_string()
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string()
            };
            let _ = s.write_all(reply.as_bytes());
        }
    });
    (addr, rx)
}

#[tokio::test]
async fn docker_feed_and_guarded_control() {
    let (addr, rx) = fake_engine();
    std::env::set_var("DOCKER_HOST", format!("tcp://{addr}"));
    let h = Harness::new(false).await;
    std::env::remove_var("DOCKER_HOST");
    save(
        &h,
        vec![
            widget("d", "docker", 0, 0, json!({"control": true})),
            widget("r", "docker", 3, 0, json!({})),
        ],
    )
    .await;
    let _stream = attach(&h).await;
    let e = feed(&h, "sys-docker").await;
    assert_eq!(e.data["available"], true);
    assert_eq!(e.data["containers"][0]["name"], "web");
    let id = "aaaaaaaaaaaa1111";

    // read-only widget (control off): refused, nothing reaches the engine
    let a = act(&h, "r", "sys.docker", json!({"id": id, "op": "stop"})).await;
    assert_eq!(a["ok"], false);
    assert!(a["error"].as_str().unwrap().contains("switched off"));
    // bad operation, bad id, id that is not listed
    for args in [
        json!({"id": id, "op": "rm"}),
        json!({"id": "../x", "op": "stop"}),
        json!({"id": "bbbbbbbbbbbb2222", "op": "stop"}),
    ] {
        assert_eq!(act(&h, "d", "sys.docker", args).await["ok"], false);
    }
    while rx.try_recv().is_ok() {}
    let a = act(&h, "d", "sys.docker", json!({"id": id, "op": "stop"})).await;
    assert_eq!(a["ok"], true, "{a}");
    let mut saw_stop = false;
    for _ in 0..50 {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(l) if l.starts_with("POST /containers/aaaaaaaaaaaa1111/stop") => {
                saw_stop = true;
                break;
            }
            Ok(l) => assert!(!l.starts_with("POST"), "unexpected {l}"),
            Err(_) => break,
        }
    }
    assert!(saw_stop);
    h.agent.shutdown().await;
}
