mod common;

use std::sync::Arc;

use common::*;
use rustbox_agent::server::{FakeStats, ManualClock};
use rustbox_sim::SimPhone;

#[tokio::test]
async fn editor_is_served_on_local_while_api_still_works() {
    let dir = tempfile::tempdir().unwrap();
    let agent = start_with(
        dir.path(),
        Ports::default(),
        Opts {
            lan: false,
            editor: true,
        },
        Arc::new(FakeStats::new()),
        Arc::new(ManualClock::new(T0)),
    )
    .await;
    let local = SimPhone::usb(agent.local_addr);
    let r = local.request("GET", "/", None).await.unwrap();
    assert_eq!(r.status, 200);
    assert!(
        r.header("content-type")
            .unwrap_or("")
            .starts_with("text/html"),
        "{:?}",
        r.header("content-type")
    );
    let body = r.text().to_lowercase();
    assert!(
        body.contains("<html") || body.contains("<!doctype"),
        "{body}"
    );

    assert_eq!(local.get_info().await.unwrap().pc, "SIM-PC");
    assert!(!local.get_config().await.unwrap().pages.is_empty());
    assert_eq!(
        local
            .request("GET", "/api/templates", None)
            .await
            .unwrap()
            .status,
        200
    );

    // The editor UI is local-only: the USB listener must not serve it.
    let usb = SimPhone::usb(agent.usb_addr);
    let r = usb.request("GET", "/", None).await.unwrap();
    assert!(
        r.status == 403 || r.status == 404 || r.status == 401,
        "{}",
        r.status
    );
    assert!(!r.text().to_lowercase().contains("<html"));
    agent.shutdown().await;
}
