mod common;

use std::sync::Arc;

use common::*;
use rustbox_agent::server::ManualClock;
use rustbox_agent::stats::SystemStats;
use rustbox_protocol::SseEvent;

#[tokio::test]
async fn system_stats_over_the_stream_are_sane() {
    let dir = tempfile::tempdir().unwrap();
    let agent = start_with(
        dir.path(),
        Ports::default(),
        Opts {
            lan: false,
            editor: false,
        },
        Arc::new(SystemStats::new()),
        Arc::new(ManualClock::new(T0)),
    )
    .await;
    let phone = rustbox_sim::SimPhone::usb(agent.usb_addr);
    phone.pair_usb().await.unwrap();
    let mut stream = phone.stream();
    stream
        .collect_until(secs(20), |e| {
            e.iter().filter(|x| matches!(x, SseEvent::Stats(_))).count() >= 3
        })
        .await;
    let stats = phone.stats_events();
    assert!(stats.len() >= 3, "got {}", stats.len());
    for w in stats.windows(2) {
        assert!(w[1].1.ev > w[0].1.ev);
    }
    for (_, s) in &stats {
        assert!((0.0..=100.0).contains(&s.cpu.total), "cpu {}", s.cpu.total);
        assert!(!s.cpu.cores.is_empty());
        assert!(s.cpu.cores.iter().all(|c| (0.0..=100.0).contains(c)));
        assert!(s.ram.total > 0);
        assert!(s.ram.used <= s.ram.total);
        assert!((0.0..=100.0).contains(&s.ram.percent));
        assert!(!s.disks.is_empty(), "no disks reported");
        for d in &s.disks {
            assert!(d.total > 0.0 && (0.0..=100.0).contains(&d.percent), "{d:?}");
        }
        assert!(s.t > 1_600_000_000_000);
    }
    drop(stream);
    agent.shutdown().await;
}
