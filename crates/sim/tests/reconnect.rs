mod common;

use std::sync::Arc;

use common::*;
use rustbox_agent::server::FakeStats;
use rustbox_protocol::SseEvent;
use rustbox_sim::{ConnState, Record};

#[tokio::test]
async fn agent_restart_is_detected_and_stream_resumes_with_same_key() {
    let t = TestAgent::new(false).await;
    let ports = t.ports();
    let TestAgent {
        agent, dir, clock, ..
    } = t;

    let phone = rustbox_sim::SimPhone::usb(agent.usb_addr).with_config(fast());
    let data = phone.pair_usb().await.unwrap();
    let key = data.key.clone();
    let mut stream = phone.stream();
    stream
        .collect_until(secs(8), |e| {
            e.iter().filter(|x| matches!(x, SseEvent::Stats(_))).count() >= 2
        })
        .await;
    assert_eq!(phone.current_state(), ConnState::Usb);

    // Kill the agent mid-stream.
    agent.shutdown().await;
    assert!(
        phone.wait_state(ConnState::Offline, secs(5)).await,
        "phone did not notice the drop"
    );
    // While down it keeps trying: polling and connecting both fail, with growing backoff.
    assert!(
        phone
            .wait_until(secs(5), |l| {
                l.iter().any(|r| matches!(r.rec, Record::PollFailed(_)))
                    && l.iter().any(|r| matches!(r.rec, Record::ConnectFailed(_)))
            })
            .await
    );

    // Restart on the same ports and data dir.
    let agent2 = start_with(
        dir.path(),
        ports,
        Opts {
            lan: false,
            editor: false,
        },
        Arc::new(FakeStats::new()),
        clock.clone(),
    )
    .await;
    assert_eq!(agent2.usb_addr.port(), ports.usb);
    assert!(
        phone.wait_state(ConnState::Usb, secs(15)).await,
        "phone did not reconnect"
    );
    assert_eq!(
        phone.key().as_deref(),
        Some(key.as_str()),
        "key must be unchanged"
    );
    assert!(phone.connect_count() >= 2);
    assert!(phone.drop_count() >= 1);

    // Stats resume (new agent instance restarts ev from 1, so only check arrival).
    let n = phone.stats_events().len();
    assert!(
        phone
            .wait_until(secs(6), |_| phone.stats_events().len() >= n + 2)
            .await,
        "no stats after reconnect"
    );
    // The old key is still accepted by the new instance (persisted hash).
    assert_eq!(phone.get_info().await.unwrap().pc, "SIM-PC");
    drop(stream);
    agent2.shutdown().await;
}
