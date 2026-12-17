mod common;

use std::time::Duration;

use common::*;
use rustbox_protocol::SseEvent;
use rustbox_sim::{ConnState, Error};

#[tokio::test]
async fn usb_requires_key_then_streams_hello_config_and_ordered_stats() {
    let t = TestAgent::new(false).await;
    let phone = t.usb_phone();

    // No key: 401 on authenticated routes.
    for path in ["/api/info", "/api/state", "/api/config", "/api/stream"] {
        let r = phone.request("GET", path, None).await.unwrap();
        assert_eq!(r.status, 401, "{path}");
        assert!(r.error_message().is_some());
    }
    // A wrong key is no better.
    let r = phone
        .request_with_key("GET", "/api/info", Some(&"0".repeat(64)), None)
        .await
        .unwrap();
    assert_eq!(r.status, 401);
    assert!(matches!(
        phone.get_state().await,
        Err(Error::Status { status: 401, .. })
    ));

    // USB handshake mints a key and the Wi-Fi details.
    let data = phone.pair_usb().await.unwrap();
    assert_eq!(data.key.len(), 64);
    assert_eq!(data.pc, "SIM-PC");
    assert_eq!(data.fingerprint, t.agent.fingerprint);
    assert_eq!(phone.key().as_deref(), Some(data.key.as_str()));
    assert_eq!(phone.get_info().await.unwrap().pc, "SIM-PC");

    let mut stream = phone.stream();
    let evs = stream
        .collect_until(secs(10), |e| {
            e.iter().filter(|x| matches!(x, SseEvent::Stats(_))).count() >= 4
        })
        .await;
    assert!(phone.wait_state(ConnState::Usb, secs(1)).await);

    // hello first, config second.
    assert!(
        matches!(&evs[0], SseEvent::Hello(i) if i.pc == "SIM-PC" && i.usb_port == t.agent.usb_addr.port())
    );
    assert!(matches!(&evs[1], SseEvent::Config(c) if c.config_rev == t.agent.config().config_rev));

    let stats: Vec<_> = phone.stats_events();
    assert!(stats.len() >= 4, "got {} stats events", stats.len());
    for w in stats.windows(2) {
        assert!(w[1].1.ev > w[0].1.ev, "ev must strictly increase");
    }
    // ~1 s apart (the first one may be the cached initial sample, so skip it).
    for w in stats[1..].windows(2) {
        let dt = w[1].0.duration_since(w[0].0);
        assert!(
            dt > Duration::from_millis(600) && dt < Duration::from_millis(1800),
            "stats spacing {dt:?}"
        );
    }
    assert!(stats.iter().all(|(_, s)| s.t > 0));
    assert_eq!(phone.connect_count(), 1);
    assert_eq!(phone.drop_count(), 0);
    drop(stream);
    t.agent.shutdown().await;
}

#[tokio::test]
async fn sampler_is_idle_without_clients() {
    let t = TestAgent::new(false).await;
    let phone = t.usb_phone();
    phone.pair_usb().await.unwrap();

    // Nobody attached: the sampler must not run.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(t.stats.calls(), 0, "sampled with no client attached");

    let mut stream = phone.stream();
    let evs = stream
        .collect_until(secs(8), |e| {
            e.iter().filter(|x| matches!(x, SseEvent::Stats(_))).count() >= 2
        })
        .await;
    assert!(evs.iter().any(|e| matches!(e, SseEvent::Stats(_))));
    assert!(t.stats.calls() >= 2);
    assert_eq!(t.agent.sse_clients(), 1);

    drop(stream);
    // Wait for the agent to notice the disconnect, then the call counter must freeze.
    let mut waited = 0;
    while t.agent.sse_clients() != 0 && waited < 100 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        waited += 1;
    }
    assert_eq!(
        t.agent.sse_clients(),
        0,
        "client not detached after the phone left"
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    let frozen = t.stats.calls();
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(
        t.stats.calls(),
        frozen,
        "sampler kept running without clients"
    );
    t.agent.shutdown().await;
}

#[tokio::test]
async fn page_event_reaches_the_phone() {
    let t = TestAgent::new(false).await;
    let phone = t.usb_phone();
    phone.pair_usb().await.unwrap();
    let mut stream = phone.stream();
    stream.next_timeout(secs(5)).await.expect("hello");
    t.agent.send_page("second");
    let evs = stream
        .collect_until(secs(5), |e| {
            e.iter().any(|x| matches!(x, SseEvent::Page(_)))
        })
        .await;
    assert!(evs
        .iter()
        .any(|e| matches!(e, SseEvent::Page(p) if p.page == "second")));
    t.agent.shutdown().await;
}
