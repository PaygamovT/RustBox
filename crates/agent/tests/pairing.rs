mod common;

use common::*;
use reqwest::StatusCode;
use rustbox_protocol::{Info, PairClaimResponse, PairData, PairStart, KEY_HEADER};
use sha2::{Digest, Sha256};

async fn start_pairing(h: &Harness) -> PairStart {
    h.http
        .post(h.local("/api/pair/start"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn claim(h: &Harness, code: &str) -> reqwest::Response {
    h.pinned_client()
        .post(h.lan("/api/pair/claim"))
        .json(&serde_json::json!({"code": code, "device": "Pixel 4a"}))
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn lan_pairing_flow_with_pinned_certificate() {
    let h = Harness::new(true).await;
    // The served certificate is the one whose fingerprint the agent advertises.
    let pem = std::fs::read(h.dir.path().join("cert.pem")).unwrap();
    let der = rustls_pemfile_der(&pem);
    assert_eq!(hex::encode(Sha256::digest(&der)), h.agent.fingerprint);

    // An unpinned client must refuse the self-signed certificate.
    let plain = reqwest::Client::new();
    assert!(plain.get(h.lan("/api/info")).send().await.is_err());

    let p = start_pairing(&h).await;
    assert!(p.enabled);
    assert_eq!(p.code.len(), 6);
    assert_eq!(p.pc, "TEST-PC");
    assert_eq!(p.check.len(), 8);
    assert_eq!(p.expires_at, 1_700_000_000_000 + 120_000);
    assert!(p.link.starts_with("rustbox://pair?pc=TEST-PC&fp="));
    assert!(p.link.contains(&h.agent.fingerprint));
    assert!(p.link.ends_with(&format!("code={}", p.code)));
    assert!(p.qr.contains("<svg"));

    // Claim without a key works on LAN; other routes still need one.
    let r = claim(&h, &p.code).await;
    assert_eq!(r.status(), StatusCode::OK);
    let c: PairClaimResponse = r.json().await.unwrap();
    assert_eq!(c.key.len(), 64);
    assert_eq!(c.name, "TEST-PC");

    let cl = h.pinned_client();
    assert_eq!(
        cl.get(h.lan("/api/info")).send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    let info: Info = cl
        .get(h.lan("/api/info"))
        .header(KEY_HEADER, &c.key)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(info.pc, "TEST-PC");
    assert_ne!(info.lan_port, 0);

    // Single use.
    assert_eq!(claim(&h, &p.code).await.status(), StatusCode::GONE);

    let st: serde_json::Value = h
        .http
        .get(h.local("/api/pair/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["claims"], 1);

    // Local-only routes are forbidden on LAN, GET /api/pair too.
    for (m, path) in [
        ("POST", "/api/pair/start"),
        ("PUT", "/api/config"),
        ("GET", "/api/pair"),
    ] {
        let r = cl
            .request(m.parse().unwrap(), h.lan(path))
            .header(KEY_HEADER, &c.key)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::FORBIDDEN, "{m} {path}");
    }
    h.agent.shutdown().await;
}

fn rustls_pemfile_der(pem: &[u8]) -> Vec<u8> {
    use rustls::pki_types::pem::PemObject;
    rustls::pki_types::CertificateDer::from_pem_slice(pem)
        .unwrap()
        .to_vec()
}

#[tokio::test]
async fn five_wrong_attempts_invalidate_the_code() {
    let h = Harness::new(true).await;
    let p = start_pairing(&h).await;
    let bad = if p.code == "000000" {
        "111111"
    } else {
        "000000"
    };
    for _ in 0..5 {
        assert_eq!(claim(&h, bad).await.status(), StatusCode::FORBIDDEN);
    }
    // Even the right code is dead now.
    assert_eq!(claim(&h, &p.code).await.status(), StatusCode::GONE);
    h.agent.shutdown().await;
}

#[tokio::test]
async fn code_expires_after_120_seconds() {
    let h = Harness::new(true).await;
    let p = start_pairing(&h).await;
    h.clock.advance_ms(119_000);
    // still valid just before the deadline: use a second code to prove expiry separately
    let p2 = start_pairing(&h).await;
    assert_eq!(p2.attempt, p.attempt + 1);
    h.clock.advance_ms(120_000);
    assert_eq!(claim(&h, &p2.code).await.status(), StatusCode::GONE);
    let p3 = start_pairing(&h).await;
    h.clock.advance_ms(119_999);
    assert_eq!(claim(&h, &p3.code).await.status(), StatusCode::OK);
    h.agent.shutdown().await;
}

#[tokio::test]
async fn cancel_and_usb_pair_data() {
    let h = Harness::new(true).await;
    let p = start_pairing(&h).await;
    let r = h
        .http
        .post(h.local("/api/pair/cancel"))
        .json(&serde_json::json!({"attempt": p.attempt}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(claim(&h, &p.code).await.status(), StatusCode::GONE);

    let d: PairData = h
        .http
        .get(h.usb("/api/pair"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(d.fingerprint, h.agent.fingerprint);
    assert_eq!(d.pc, "TEST-PC");
    assert_eq!(d.port, h.agent.current_lan_addr().unwrap().port());
    assert_eq!(d.key.len(), 64);
    let d2: PairData = h
        .http
        .get(h.local("/api/pair"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_ne!(d.key, d2.key, "each call mints a new key");
    h.agent.shutdown().await;
}

#[tokio::test]
async fn lan_listener_follows_config_and_pairing_disabled_while_off() {
    let h = Harness::new(false).await;
    assert!(h.agent.current_lan_addr().is_none());
    let p = start_pairing(&h).await;
    assert!(!p.enabled);
    assert!(p.code.is_empty());

    let mut cfg = h.agent.config();
    cfg.lan.enabled = true;
    let r = h
        .http
        .put(h.local("/api/config"))
        .json(&cfg)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert!(h.agent.current_lan_addr().is_some());
    let p = start_pairing(&h).await;
    assert!(p.enabled);
    assert_eq!(claim(&h, &p.code).await.status(), StatusCode::OK);

    cfg.lan.enabled = false;
    h.http
        .put(h.local("/api/config"))
        .json(&cfg)
        .send()
        .await
        .unwrap();
    assert!(h.agent.current_lan_addr().is_none());
    h.agent.shutdown().await;
}
