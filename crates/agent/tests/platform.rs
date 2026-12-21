//! Protocol v2 widget platform, end to end against an in-process agent.

mod common;

use std::time::Duration;

use common::*;
use reqwest::StatusCode;
use rustbox_protocol::{
    ActionResponse, Config, FeedEvent, FeedInfo, Info, Page, SecretsList, SseEvent, SseParser,
    Widget, KEY_HEADER,
};
use serde_json::{json, Value};

struct Sse {
    resp: reqwest::Response,
    parser: SseParser,
    pending: std::collections::VecDeque<SseEvent>,
}

impl Sse {
    async fn connect(url: String, key: Option<&str>) -> Sse {
        let mut r = reqwest::Client::new().get(url);
        if let Some(k) = key {
            r = r.header(KEY_HEADER, k);
        }
        Sse {
            resp: r.send().await.unwrap(),
            parser: SseParser::new(),
            pending: Default::default(),
        }
    }

    async fn next(&mut self) -> SseEvent {
        loop {
            if let Some(e) = self.pending.pop_front() {
                return e;
            }
            let chunk = tokio::time::timeout(Duration::from_secs(5), self.resp.chunk())
                .await
                .expect("sse stalled")
                .unwrap()
                .expect("stream ended");
            for raw in self.parser.push(std::str::from_utf8(&chunk).unwrap()) {
                self.pending.push_back(raw.parse().unwrap());
            }
        }
    }

    async fn until<T>(&mut self, mut f: impl FnMut(&SseEvent) -> Option<T>) -> T {
        for _ in 0..100 {
            let e = self.next().await;
            if let Some(v) = f(&e) {
                return v;
            }
        }
        panic!("expected event never arrived");
    }
}

fn demo_config(mut cfg: Config) -> Config {
    cfg.pages = vec![Page {
        id: "home".into(),
        title: "Home".into(),
        widgets: vec![
            Widget {
                id: "w1".into(),
                kind: "demo-counter".into(),
                w: 3,
                h: 2,
                ..Widget::default()
            },
            Widget {
                id: "clk".into(),
                kind: "clock".into(),
                x: 6,
                w: 3,
                h: 2,
                ..Widget::default()
            },
        ],
        ..Page::default()
    }];
    cfg
}

async fn save_demo_config(h: &Harness) {
    let cfg = demo_config(h.agent.config());
    let r = h
        .http
        .put(h.local("/api/config"))
        .json(&cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK, "{}", r.text().await.unwrap());
}

async fn action(h: &Harness, url: String, key: Option<&str>, body: Value) -> (StatusCode, Value) {
    let mut r = h.http.post(url).json(&body);
    if let Some(k) = key {
        r = r.header(KEY_HEADER, k);
    }
    let r = r.send().await.unwrap();
    let code = r.status();
    (code, r.json().await.unwrap_or(Value::Null))
}

fn bump() -> Value {
    json!({"page": "home", "widget": "w1", "action": "demo.bump", "args": {}})
}

#[tokio::test]
async fn info_protocol_2_and_hello() {
    let h = Harness::new(false).await;
    let i: Info = h
        .http
        .get(h.local("/api/info"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(i.protocol, 2);
    let mut sse = Sse::connect(h.local("/api/stream"), None).await;
    assert!(matches!(sse.next().await, SseEvent::Hello(i) if i.protocol == 2));
    h.agent.shutdown().await;
}

#[tokio::test]
async fn demo_feed_over_sse_and_action_bump() {
    let h = Harness::new(false).await;
    let mut sse = Sse::connect(h.local("/api/stream"), None).await;
    save_demo_config(&h).await;
    let first: FeedEvent = sse
        .until(|e| match e {
            SseEvent::Feed(f) if f.id == "demo" => Some(f.clone()),
            _ => None,
        })
        .await;
    assert!(first.ok && first.error.is_none());
    assert_eq!(first.data["n"], 0);
    assert!(first.data["t"].as_u64().unwrap() > 0);

    let (code, body) = action(&h, h.local("/api/action"), None, bump()).await;
    assert_eq!(code, StatusCode::OK);
    let r: ActionResponse = serde_json::from_value(body).unwrap();
    assert!(r.ok);
    assert_eq!(r.data, Some(json!(1)));
    // The action pokes the widget's feeds, so the new value arrives well before the next tick.
    let bumped = sse
        .until(|e| match e {
            SseEvent::Feed(f) if f.id == "demo" && f.data["n"] == 1 => Some(f.rev),
            _ => None,
        })
        .await;
    assert!(bumped > first.rev);
    h.agent.shutdown().await;
}

#[tokio::test]
async fn new_sse_client_gets_cached_feeds_right_after_config() {
    let h = Harness::new(false).await;
    save_demo_config(&h).await;
    let mut a = Sse::connect(h.local("/api/stream"), None).await;
    a.until(|e| matches!(e, SseEvent::Feed(f) if f.id == "demo").then_some(()))
        .await;
    let mut b = Sse::connect(h.local("/api/stream"), None).await;
    assert!(matches!(b.next().await, SseEvent::Hello(_)));
    assert!(matches!(b.next().await, SseEvent::Config(_)));
    // the always-on `attention` feed (hooks, group wave 5) may come first
    b.until(|e| matches!(e, SseEvent::Feed(f) if f.id == "demo").then_some(()))
        .await;
    h.agent.shutdown().await;
}

#[tokio::test]
async fn feed_polling_and_diagnostics() {
    let h = Harness::new(false).await;
    // The demo feed is not active yet (the default config's tiles have feeds of their own).
    let r = h.http.get(h.local("/api/feed/demo")).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
    let list: Vec<FeedInfo> = h
        .http
        .get(h.local("/api/feeds"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(list.iter().all(|f| f.id != "demo"));

    save_demo_config(&h).await;
    assert_eq!(h.agent.sse_clients(), 0, "polling needs no SSE client");
    let e: FeedEvent = h
        .http
        .get(h.local("/api/feed/demo"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(e.ok && e.rev >= 1);
    assert_eq!(e.data["n"], 0);
    let e2: FeedEvent = h
        .http
        .get(h.local("/api/feed/demo"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(e2.rev, e.rev);
    let list: Vec<FeedInfo> = h
        .http
        .get(h.local("/api/feeds"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    // the clock tile of the default layout adds its quota status feed (group ai-code)
    let list: Vec<FeedInfo> = list
        .into_iter()
        .filter(|f| f.provider != "quotas" && f.provider != "attention")
        .collect();
    assert_eq!(list.len(), 1);
    assert_eq!(
        (list[0].id.as_str(), list[0].provider.as_str()),
        ("demo", "demo")
    );
    assert_eq!(list[0].interval_ms, 1000);
    assert!(list[0].ok && list[0].last_t.is_some());

    // Unknown feed, and a URL-encoded id that is not active.
    let r = h
        .http
        .get(h.local("/api/feed/weather%3AParis"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);

    // Removing the widget deactivates the feed.
    let mut cfg = h.agent.config();
    cfg.pages[0].widgets.retain(|w| w.id != "w1");
    h.http
        .put(h.local("/api/config"))
        .json(&cfg)
        .send()
        .await
        .unwrap();
    let r = h.http.get(h.local("/api/feed/demo")).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
    h.agent.shutdown().await;
}

#[tokio::test]
async fn no_sampling_without_clients() {
    let h = Harness::new(false).await;
    save_demo_config(&h).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let list: Vec<FeedInfo> = h
        .http
        .get(h.local("/api/feeds"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list[0].last_t, None, "no client, no poll: never sampled");
    h.agent.shutdown().await;
}

#[tokio::test]
async fn action_validation() {
    let h = Harness::new(false).await;
    save_demo_config(&h).await;
    let url = h.local("/api/action");
    for (body, why) in [
        (
            json!({"page": "nope", "widget": "w1", "action": "demo.bump"}),
            "unknown page",
        ),
        (
            json!({"page": "home", "widget": "nope", "action": "demo.bump"}),
            "unknown widget",
        ),
        (
            json!({"page": "home", "widget": "clk", "action": "demo.bump"}),
            "not declared by the clock",
        ),
        (
            json!({"page": "home", "widget": "w1", "action": "demo.other"}),
            "not declared",
        ),
        (
            json!({"page": "home", "widget": "w1", "action": "demo.bump", "args": [1]}),
            "args array",
        ),
        (
            json!({"page": "home", "widget": "w1", "action": "demo.bump", "args": 3}),
            "args number",
        ),
    ] {
        let (code, body) = action(&h, url.clone(), None, body).await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{why}");
        assert_eq!(body["ok"], false, "{why}");
        assert!(body["error"].is_string());
    }
    let r = h.http.post(&url).body("{nope").send().await.unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    // args null / absent are fine.
    let (code, _) = action(
        &h,
        url.clone(),
        None,
        json!({"page": "home", "widget": "w1", "action": "demo.bump"}),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    let (code, _) = action(
        &h,
        url,
        None,
        json!({"page": "home", "widget": "w1", "action": "demo.bump", "args": null}),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    h.agent.shutdown().await;
}

#[tokio::test]
async fn action_rate_limit_is_20_per_second_per_key() {
    let h = Harness::new(false).await;
    save_demo_config(&h).await;
    // The harness clock is frozen, so all calls fall into one window.
    let mut codes = Vec::new();
    for _ in 0..25 {
        codes.push(action(&h, h.local("/api/action"), None, bump()).await.0);
    }
    assert_eq!(codes.iter().filter(|c| **c == StatusCode::OK).count(), 20);
    assert_eq!(
        codes
            .iter()
            .filter(|c| **c == StatusCode::TOO_MANY_REQUESTS)
            .count(),
        5
    );
    // Another key has its own budget.
    let key = h.usb_key().await;
    let (code, _) = action(&h, h.usb("/api/action"), Some(&key), bump()).await;
    assert_eq!(code, StatusCode::OK);
    h.agent.shutdown().await;
}

#[tokio::test]
async fn usb_requires_key_and_secrets_are_local_only() {
    let h = Harness::new(false).await;
    save_demo_config(&h).await;
    let key = h.usb_key().await;

    // No key.
    let (code, _) = action(&h, h.usb("/api/action"), None, bump()).await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);
    for path in ["/api/feed/demo", "/api/widget-data/home/w1"] {
        let r = h.http.get(h.usb(path)).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED, "{path}");
    }
    // With key: phone routes work.
    let (code, _) = action(&h, h.usb("/api/action"), Some(&key), bump()).await;
    assert_eq!(code, StatusCode::OK);
    let r = h
        .http
        .get(h.usb("/api/feed/demo"))
        .header(KEY_HEADER, &key)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let r = h
        .http
        .get(h.usb("/api/widget-data/home/w1"))
        .header(KEY_HEADER, &key)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    // Local-only routes are 403 over USB even with a valid key.
    for (m, path) in [
        ("GET", "/api/secrets"),
        ("PUT", "/api/secrets"),
        ("GET", "/api/feeds"),
    ] {
        let req = if m == "GET" {
            h.http.get(h.usb(path))
        } else {
            h.http
                .put(h.usb(path))
                .json(&json!({"name": "a", "value": "b"}))
        };
        let r = req.header(KEY_HEADER, &key).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::FORBIDDEN, "{m} {path}");
    }
    h.agent.shutdown().await;
}

#[tokio::test]
async fn lan_listener_applies_the_same_rules() {
    let h = Harness::new(true).await;
    save_demo_config(&h).await;
    let c = h.pinned_client();
    let r = c.get(h.lan("/api/secrets")).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
    let r = c
        .post(h.lan("/api/action"))
        .json(&bump())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    let key = h.usb_key().await;
    let r = c
        .post(h.lan("/api/action"))
        .header(KEY_HEADER, key)
        .json(&bump())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    h.agent.shutdown().await;
}

#[tokio::test]
async fn widget_data_round_trip_event_limits_and_cleanup() {
    let h = Harness::new(false).await;
    save_demo_config(&h).await;
    let url = h.local("/api/widget-data/home/w1");
    let d: Value = h.http.get(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!(d, json!({}));

    let mut sse = Sse::connect(h.local("/api/stream"), None).await;
    let r = h
        .http
        .put(&url)
        .json(&json!({"items": ["a", "b"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let ev = sse
        .until(|e| match e {
            SseEvent::WidgetData(d) => Some(d.clone()),
            _ => None,
        })
        .await;
    assert_eq!(
        (ev.page.as_str(), ev.widget.as_str(), ev.rev),
        ("home", "w1", 1)
    );
    assert_eq!(ev.data, json!({"items": ["a", "b"]}));
    let d: Value = h.http.get(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!(d, json!({"items": ["a", "b"]}));
    assert!(h.dir.path().join("widget-data/home__w1.json").exists());

    // Limits and bad input.
    let big = json!({"x": "a".repeat(70 * 1024)});
    let r = h.http.put(&url).json(&big).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let r = h.http.put(&url).body("not json").send().await.unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    for bad in [
        "/api/widget-data/home/nope",
        "/api/widget-data/nope/w1",
        "/api/widget-data/..%2F/w1",
    ] {
        let r = h.http.get(h.local(bad)).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::NOT_FOUND, "{bad}");
    }
    let d: Value = h.http.get(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!(
        d,
        json!({"items": ["a", "b"]}),
        "failed puts changed nothing"
    );

    // Data goes away with the widget.
    let mut cfg = h.agent.config();
    cfg.pages[0].widgets.retain(|w| w.id != "w1");
    h.http
        .put(h.local("/api/config"))
        .json(&cfg)
        .send()
        .await
        .unwrap();
    assert!(!h.dir.path().join("widget-data/home__w1.json").exists());
    h.agent.shutdown().await;
}

#[tokio::test]
async fn secrets_names_only_and_delete() {
    let h = Harness::new(false).await;
    let put = |body: Value| h.http.put(h.local("/api/secrets")).json(&body).send();
    let r = put(json!({"name": "slack_token", "value": "xoxb-very-secret"}))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let body = r.text().await.unwrap();
    assert!(!body.contains("xoxb"), "PUT must not echo values");
    put(json!({"name": "a", "value": "1"})).await.unwrap();
    let text = h
        .http
        .get(h.local("/api/secrets"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!text.contains("xoxb"));
    let l: SecretsList = serde_json::from_str(&text).unwrap();
    assert_eq!(l.keys, ["a", "slack_token"]);
    assert!(std::fs::read_to_string(h.dir.path().join("secrets.json"))
        .unwrap()
        .contains("xoxb-very-secret"));

    let r = put(json!({"name": "a", "value": null})).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let l: SecretsList = h
        .http
        .get(h.local("/api/secrets"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(l.keys, ["slack_token"]);
    for bad in [
        json!({"name": "", "value": "x"}),
        json!({"name": "../x", "value": "x"}),
        json!({"name": "a b", "value": "x"}),
    ] {
        assert_eq!(put(bad).await.unwrap().status(), StatusCode::BAD_REQUEST);
    }
    h.agent.shutdown().await;
}

#[tokio::test]
async fn stack_children_receive_their_actions_and_feeds() {
    let h = Harness::new(false).await;
    let mut cfg = h.agent.config();
    cfg.pages = vec![rustbox_protocol::Page {
        id: "home".into(),
        title: "Home".into(),
        widgets: vec![rustbox_protocol::Widget {
            id: "s".into(),
            kind: "stack".into(),
            x: 0,
            y: 0,
            w: 6,
            h: 4,
            options: json!({"widgets": [
                {"type": "clock"},
                {"type": "demo-counter"},
                {"type": "demo-counter", "enabled": false}
            ]})
            .as_object()
            .unwrap()
            .clone(),
        }],
        ..Page::default()
    }];
    let r = h
        .http
        .put(h.local("/api/config"))
        .json(&cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK, "{}", r.text().await.unwrap());
    let url = h.local("/api/action");
    let act = |w: &str| json!({"page": "home", "widget": w, "action": "demo.bump"});
    let (code, body) = action(&h, url.clone(), None, act("s.1")).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    // the stack itself, a child that does not declare the action, a disabled and a missing child
    for w in ["s", "s.0", "s.2", "s.9"] {
        let (code, _) = action(&h, url.clone(), None, act(w)).await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{w}");
    }
    // the child's feed is active although only the stack is on the page
    let mut sse = Sse::connect(h.local("/api/stream"), None).await;
    sse.until(|e| match e {
        SseEvent::Feed(f) if f.id == "demo" => Some(()),
        _ => None,
    })
    .await;
    h.agent.shutdown().await;
}
