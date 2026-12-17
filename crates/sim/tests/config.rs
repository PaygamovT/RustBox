mod common;

use std::sync::Arc;

use common::*;
use rustbox_agent::server::{FakeStats, ManualClock};
use rustbox_protocol::{Config, Page, SseEvent};
use rustbox_sim::Error;

fn page(id: &str) -> Page {
    serde_json::from_value(serde_json::json!({"id": id, "title": id, "widgets": [
        {"id": "w1", "type": "clock", "x": 0, "y": 0, "w": 3, "h": 2, "options": {}}
    ]}))
    .unwrap()
}

#[tokio::test]
async fn put_config_valid_invalid_and_forbidden_from_usb() {
    let t = TestAgent::new(false).await;
    let usb = t.usb_phone();
    usb.pair_usb().await.unwrap();
    let local = t.local_phone();

    let mut stream = usb.stream();
    stream.next_timeout(secs(5)).await.expect("hello");
    let before = usb.get_config().await.unwrap();

    // Valid: 200, rev bumps, connected phone gets a `config` event.
    let mut next = before.clone();
    next.pages.push(page("extra"));
    let stored: Config = local.put_json("/api/config", &next).await.unwrap();
    assert_eq!(stored.config_rev, before.config_rev + 1);
    assert!(stored.pages.iter().any(|p| p.id == "extra"));
    let evs = stream
        .collect_until(secs(5), |e| {
            e.iter()
                .any(|x| matches!(x, SseEvent::Config(c) if c.config_rev == stored.config_rev))
        })
        .await;
    let got = evs
        .iter()
        .rev()
        .find_map(|e| match e {
            SseEvent::Config(c) => Some(c.clone()),
            _ => None,
        })
        .expect("config event after PUT");
    assert_eq!(got, stored);
    assert_eq!(usb.get_config().await.unwrap(), stored);

    // Invalid (grid too big / overlapping widgets / unknown type): 400, nothing changes.
    let mut bad = stored.clone();
    bad.grid.cols = 0;
    let r = local
        .request(
            "PUT",
            "/api/config",
            Some(&serde_json::to_vec(&bad).unwrap()),
        )
        .await
        .unwrap();
    assert_eq!(r.status, 400, "{}", r.text());
    assert!(r.error_message().unwrap().contains("cols"));
    let mut dup = stored.clone();
    dup.pages.push(page("extra"));
    let r = local
        .request(
            "PUT",
            "/api/config",
            Some(&serde_json::to_vec(&dup).unwrap()),
        )
        .await
        .unwrap();
    assert_eq!(r.status, 400);
    let r = local
        .request("PUT", "/api/config", Some(b"{not json"))
        .await
        .unwrap();
    assert_eq!(r.status, 400);
    assert_eq!(
        usb.get_config().await.unwrap().config_rev,
        stored.config_rev
    );

    // From the USB listener: 403 even with a valid key.
    let r = usb
        .request(
            "PUT",
            "/api/config",
            Some(&serde_json::to_vec(&stored).unwrap()),
        )
        .await
        .unwrap();
    assert_eq!(r.status, 403);
    assert_eq!(
        usb.get_config().await.unwrap().config_rev,
        stored.config_rev
    );
    drop(stream);
    t.agent.shutdown().await;
}

#[tokio::test]
async fn layout_persists_across_restart_with_same_data_dir() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(ManualClock::new(T0));
    let opts = || Opts {
        lan: false,
        editor: false,
    };
    let a = start_with(
        dir.path(),
        Ports::default(),
        opts(),
        Arc::new(FakeStats::new()),
        clock.clone(),
    )
    .await;
    let local = rustbox_sim::SimPhone::usb(a.local_addr);
    let mut cfg = local.get_config().await.unwrap();
    cfg.pages.push(page("kept"));
    cfg.theme.accent = "#123456".into();
    let stored: Config = local.put_json("/api/config", &cfg).await.unwrap();
    a.shutdown().await;

    let b = start_with(
        dir.path(),
        Ports::default(),
        opts(),
        Arc::new(FakeStats::new()),
        clock,
    )
    .await;
    let after = rustbox_sim::SimPhone::usb(b.local_addr)
        .get_config()
        .await
        .unwrap();
    assert_eq!(after, stored);
    assert!(after.pages.iter().any(|p| p.id == "kept"));
    assert_eq!(after.theme.accent, "#123456");
    b.shutdown().await;
}

#[tokio::test]
async fn unknown_route_and_error_shape() {
    let t = TestAgent::new(false).await;
    let r = t
        .local_phone()
        .request("GET", "/api/nope", None)
        .await
        .unwrap();
    assert!(r.status == 404 || r.status == 405, "{}", r.status);
    // Wrong state query returns 304 only when ev matches the current counter.
    let local = t.local_phone();
    let s = local.get_state().await.unwrap();
    let r = local
        .request("GET", &format!("/api/state?ev={}", s.ev), None)
        .await
        .unwrap();
    assert_eq!(r.status, 304);
    assert!(matches!(
        local.get_json::<serde_json::Value>("/api/nope").await,
        Err(Error::Status { .. })
    ));
    t.agent.shutdown().await;
}
