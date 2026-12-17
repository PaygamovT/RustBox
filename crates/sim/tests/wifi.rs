mod common;

use common::*;
use rustbox_protocol::{check_string, PairStart, SseEvent};
use rustbox_sim::{ConnState, Error, SimPhone};

async fn start_pairing(t: &TestAgent) -> PairStart {
    t.local_phone()
        .post_json::<(), PairStart>("/api/pair/start", None)
        .await
        .unwrap()
}

#[tokio::test]
async fn wifi_pairing_over_pinned_https_then_key_works() {
    let t = TestAgent::new(true).await;
    let p = start_pairing(&t).await;
    assert!(p.enabled);
    assert_eq!(p.code.len(), 6);
    assert_eq!(p.port, t.agent.current_lan_addr().unwrap().port());
    assert_eq!(p.check, check_string(&t.agent.fingerprint));
    assert!(p.link.contains(&t.agent.fingerprint));

    let phone = t.wifi_phone();
    // Not yet paired: key-protected routes answer 401 (TLS itself works, the pin matches).
    assert_eq!(
        phone
            .request("GET", "/api/info", None)
            .await
            .unwrap()
            .status,
        401
    );

    let c = phone.claim(&p.code, "Sim Pixel").await.unwrap();
    assert_eq!(c.key.len(), 64);
    assert_eq!(c.name, "SIM-PC");
    assert_eq!(phone.key().as_deref(), Some(c.key.as_str()));
    assert_eq!(phone.get_info().await.unwrap().pc, "SIM-PC");
    assert!(phone.get_state().await.unwrap().ev > 0);
    assert!(!phone.get_config().await.unwrap().pages.is_empty());

    // The claim is visible to the editor side.
    let st: serde_json::Value = t.local_phone().get_json("/api/pair/status").await.unwrap();
    assert_eq!(st["claims"], 1);

    // The paired phone can stream over TLS.
    let mut stream = phone.stream();
    let evs = stream
        .collect_until(secs(8), |e| {
            e.iter().any(|x| matches!(x, SseEvent::Stats(_)))
        })
        .await;
    assert!(matches!(evs[0], SseEvent::Hello(_)));
    assert!(phone.wait_state(ConnState::Wifi, secs(1)).await);
    drop(stream);

    // The code is single use.
    let again = SimPhone::wifi(t.lan_addr(), &t.agent.fingerprint);
    match again.claim(&p.code, "Other").await {
        Err(Error::Status { status: 410, .. }) => {}
        other => panic!("expected 410, got {other:?}"),
    }
    t.agent.shutdown().await;
}

#[tokio::test]
async fn wrong_fingerprint_is_rejected_by_the_sim() {
    let t = TestAgent::new(true).await;
    let p = start_pairing(&t).await;
    let mut bad = t.agent.fingerprint.clone();
    let flipped = if bad.starts_with('0') { "1" } else { "0" };
    bad.replace_range(0..1, flipped);
    let phone = SimPhone::wifi(t.lan_addr(), &bad);
    match phone.claim(&p.code, "Sim").await {
        Err(Error::Tls(m)) => assert!(m.to_lowercase().contains("fingerprint") || !m.is_empty()),
        other => panic!("expected TLS failure, got {other:?}"),
    }
    assert!(phone.key().is_none());
    // The code was not burned by the rejected handshake.
    let good = t.wifi_phone();
    good.claim(&p.code, "Sim").await.unwrap();

    // Case and separators in the pinned fingerprint do not matter.
    let spaced: String = t
        .agent
        .fingerprint
        .to_uppercase()
        .as_bytes()
        .chunks(2)
        .map(|c| std::str::from_utf8(c).unwrap())
        .collect::<Vec<_>>()
        .join(":");
    let p2 = start_pairing(&t).await;
    SimPhone::wifi(t.lan_addr(), &spaced)
        .claim(&p2.code, "Sim")
        .await
        .unwrap();
    t.agent.shutdown().await;
}

#[tokio::test]
async fn five_wrong_codes_lock_the_attempt() {
    let t = TestAgent::new(true).await;
    let p = start_pairing(&t).await;
    let phone = t.wifi_phone();
    let bad = if p.code == "000000" {
        "111111"
    } else {
        "000000"
    };
    for i in 0..5 {
        match phone.claim(bad, "Sim").await {
            Err(Error::Status { status: 403, .. }) => {}
            other => panic!("attempt {i}: expected 403, got {other:?}"),
        }
    }
    match phone.claim(&p.code, "Sim").await {
        Err(Error::Status { status: 410, .. }) => {}
        other => panic!("right code after lockout should be 410, got {other:?}"),
    }
    assert!(phone.key().is_none());
    // A fresh attempt works again.
    let p2 = start_pairing(&t).await;
    phone.claim(&p2.code, "Sim").await.unwrap();
    t.agent.shutdown().await;
}

#[tokio::test]
async fn code_expires_with_the_manual_clock() {
    let t = TestAgent::new(true).await;
    let p = start_pairing(&t).await;
    assert_eq!(p.expires_at, T0 + 120_000);
    t.clock.advance_ms(120_001);
    let phone = t.wifi_phone();
    match phone.claim(&p.code, "Sim").await {
        Err(Error::Status { status: 410, .. }) => {}
        other => panic!("expected 410 after expiry, got {other:?}"),
    }
    // Still valid one millisecond before the deadline.
    let p2 = start_pairing(&t).await;
    t.clock.advance_ms(119_999);
    phone.claim(&p2.code, "Sim").await.unwrap();
    t.agent.shutdown().await;
}

#[tokio::test]
async fn usb_handshake_details_match_lan_listener() {
    let t = TestAgent::new(true).await;
    let usb = t.usb_phone();
    let d = usb.pair_usb().await.unwrap();
    // A phone that learned the Wi-Fi details over USB can use the key over pinned HTTPS.
    let wifi = SimPhone::wifi(
        std::net::SocketAddr::new("127.0.0.1".parse().unwrap(), d.port),
        &d.fingerprint,
    );
    wifi.set_key(Some(d.key));
    assert_eq!(wifi.get_info().await.unwrap().pc, "SIM-PC");
    t.agent.shutdown().await;
}
