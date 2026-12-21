//! The `push` widget end to end: `POST /api/push/<key>` -> feed `push:<key>`.

mod common;

use common::*;
use reqwest::StatusCode;
use rustbox_protocol::{FeedEvent, Page, Widget, KEY_HEADER};
use serde_json::{json, Value};

#[tokio::test]
async fn push_post_reaches_the_feed_and_is_validated() {
    let h = Harness::new(false).await;
    let mut cfg = h.agent.config();
    cfg.pages = vec![Page {
        id: "home".into(),
        title: "Home".into(),
        widgets: vec![Widget {
            id: "p1".into(),
            kind: "push".into(),
            w: 3,
            h: 2,
            options: json!({ "key": "ci-build" }).as_object().unwrap().clone(),
            ..Widget::default()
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

    let post = |key: &str, body: &str| {
        h.http
            .post(h.local(&format!("/api/push/{key}?ttl=600")))
            .body(body.to_string())
            .send()
    };
    assert_eq!(
        post("ci-build", r#"{"value": 87, "unit": "%"}"#)
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    sleep_ms(1300).await;
    let e: FeedEvent = h
        .http
        .get(h.local("/api/feed/push:ci-build"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(e.ok, "{:?}", e.error);
    assert_eq!(e.data["source"], "push");
    assert_eq!(e.data["data"], json!({"value": 87, "unit": "%"}));

    // plain text is kept as a string; bad keys and big values are refused
    assert_eq!(
        post("ci-build", "all green").await.unwrap().status(),
        StatusCode::OK
    );
    assert_eq!(
        post("bad%20key", "x").await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    let big = "x".repeat(20_000);
    assert_eq!(
        post("ci-build", &big).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );

    // phones (USB/LAN, with a key) may push too; without a key they may not
    let usb = h
        .http
        .post(h.usb("/api/push/ci-build"))
        .body("1")
        .send()
        .await
        .unwrap();
    assert_eq!(usb.status(), StatusCode::UNAUTHORIZED);
    let key = h.usb_key().await;
    let usb = h
        .http
        .post(h.usb("/api/push/ci-build"))
        .header(KEY_HEADER, key)
        .body("2")
        .send()
        .await
        .unwrap();
    assert_eq!(usb.status(), StatusCode::OK);
    let _: Value = json!(null);
    h.agent.shutdown().await;
}
