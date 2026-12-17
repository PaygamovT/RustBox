//! Stall detection, backoff and the polling fallback, against a scripted fake agent.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustbox_protocol::{Info, SseEvent, State};
use rustbox_sim::{ConnState, Record, SimConfig, SimPhone};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn chunk(s: &str) -> String {
    format!("{:x}\r\n{}\r\n", s.len(), s)
}

async fn fake_agent(stream_conns: Arc<AtomicUsize>, stall_first: usize) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        let polls = Arc::new(AtomicUsize::new(0));
        loop {
            let (mut s, _) = l.accept().await.unwrap();
            let (conns, polls) = (stream_conns.clone(), polls.clone());
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                if req.starts_with("GET /api/stream") {
                    let nth = conns.fetch_add(1, Ordering::SeqCst);
                    let hello = SseEvent::Hello(Info::default()).to_sse_string();
                    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n";
                    let _ = s.write_all(head.as_bytes()).await;
                    let _ = s.write_all(chunk(&hello).as_bytes()).await;
                    if nth < stall_first {
                        // Go silent, keep the socket open: the phone must detect the stall.
                        tokio::time::sleep(Duration::from_secs(60)).await;
                    } else {
                        for ev in 1..=1000u64 {
                            let st = State {
                                ev,
                                ..State::default()
                            };
                            if s.write_all(chunk(&SseEvent::Stats(st).to_sse_string()).as_bytes())
                                .await
                                .is_err()
                            {
                                return;
                            }
                            tokio::time::sleep(Duration::from_millis(300)).await;
                        }
                    }
                } else if req.starts_with("GET /api/state") {
                    let n = polls.fetch_add(1, Ordering::SeqCst) as u64 + 1;
                    let body = serde_json::to_string(&State {
                        ev: 5000 + n,
                        ..State::default()
                    })
                    .unwrap();
                    let _ = s
                        .write_all(
                            format!(
                                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
                                body.len()
                            )
                            .as_bytes(),
                        )
                        .await;
                }
            });
        }
    });
    addr
}

#[tokio::test]
async fn stall_triggers_drop_polling_and_backed_off_reconnect() {
    let conns = Arc::new(AtomicUsize::new(0));
    let addr = fake_agent(conns.clone(), 1).await;
    let cfg = SimConfig {
        stall: Duration::from_millis(500),
        backoff_base: Duration::from_millis(300),
        backoff_max: Duration::from_millis(2000),
        poll_interval: Duration::from_millis(200),
        ..SimConfig::default()
    };
    let phone = SimPhone::usb(addr).with_config(cfg);
    phone.set_key(Some("k".repeat(64)));
    let t0 = Instant::now();
    let mut stream = phone.stream();
    assert_eq!(phone.current_state(), ConnState::Connecting);

    assert!(matches!(
        stream.next_timeout(Duration::from_secs(2)).await,
        Some(SseEvent::Hello(_))
    ));
    assert!(
        phone
            .wait_state(ConnState::Usb, Duration::from_secs(1))
            .await
    );
    // Silence: dropped after ~stall.
    assert!(
        phone
            .wait_state(ConnState::Offline, Duration::from_secs(3))
            .await
    );
    let dropped_at = t0.elapsed();
    assert!(
        dropped_at >= Duration::from_millis(450),
        "dropped too early: {dropped_at:?}"
    );
    assert!(phone
        .recorded()
        .iter()
        .any(|r| matches!(&r.rec, Record::Dropped(m) if m.contains("stall"))));

    // Reconnects (2nd stream connection works) and keeps streaming stats.
    assert!(
        phone
            .wait_state(ConnState::Usb, Duration::from_secs(5))
            .await
    );
    assert!(
        phone
            .wait_until(Duration::from_secs(3), |_| phone.stats_events().len() >= 3)
            .await
    );
    assert_eq!(conns.load(Ordering::SeqCst), 2);
    // While Offline it polled /api/state (new ev each time).
    let polled = phone.polled();
    assert!(
        !polled.is_empty(),
        "no polling fallback while the stream was down"
    );
    assert!(polled.iter().all(|s| s.ev > 5000));
    // First reconnect waited at least the first backoff step after the drop.
    let log = phone.recorded();
    let drop_at = log
        .iter()
        .find(|r| matches!(r.rec, Record::Dropped(_)))
        .unwrap()
        .at;
    let second_connect = log
        .iter()
        .filter(|r| matches!(r.rec, Record::Connected))
        .nth(1)
        .unwrap()
        .at;
    assert!(second_connect.duration_since(drop_at) >= Duration::from_millis(280));
    drop(stream);
}

#[tokio::test]
async fn backoff_sequence_is_1_2_4_then_capped() {
    let d = SimConfig::default();
    let secs: Vec<u64> = (0..6).map(|i| d.backoff(i).as_secs()).collect();
    assert_eq!(secs, vec![1, 2, 4, 8, 10, 10]);
    assert_eq!(d.stall, Duration::from_secs(5));
    assert_eq!(d.poll_interval, Duration::from_secs(2));
    let s = SimConfig::scaled(0.1);
    assert_eq!(s.backoff(0), Duration::from_millis(100));
    assert_eq!(s.stall, Duration::from_millis(500));
}
