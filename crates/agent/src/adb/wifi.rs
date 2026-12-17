//! Wi-Fi adb auto-connect with exponential backoff.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::{watch, Mutex};

use super::parse::{parse_devices, DeviceState};
use super::runner::CommandRunner;
use super::Worker;

const BASE_DELAY: Duration = Duration::from_secs(2);
const MAX_DELAY: Duration = Duration::from_secs(60);

/// Delay before the next attempt after `failures` consecutive failures (1-based):
/// 2 s, 4 s, 8 s ... capped at 60 s.
pub fn backoff_delay(failures: u32) -> Duration {
    let exp = failures.saturating_sub(1).min(16);
    (BASE_DELAY * 2u32.pow(exp)).min(MAX_DELAY)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndpointState {
    /// Not attempted yet.
    Pending,
    Connected,
    Failed {
        error: String,
        attempts: u32,
        retry_in: Duration,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointStatus {
    pub endpoint: String,
    pub state: EndpointState,
}

struct Entry {
    endpoint: String,
    failures: u32,
    next_attempt: Instant,
    state: EndpointState,
}

/// Deterministic core: time is passed in, so tests need no sleeping.
pub struct WifiCore {
    runner: Arc<dyn CommandRunner>,
    entries: Vec<Entry>,
}

impl WifiCore {
    pub fn new(runner: Arc<dyn CommandRunner>, endpoints: Vec<String>) -> Self {
        let mut c = Self {
            runner,
            entries: Vec::new(),
        };
        c.set_endpoints(endpoints, Instant::now());
        c
    }

    /// Replaces the endpoint list, keeping state of endpoints that remain.
    pub fn set_endpoints(&mut self, endpoints: Vec<String>, now: Instant) {
        let mut next = Vec::new();
        for ep in endpoints {
            let ep = ep.trim().to_string();
            if ep.is_empty() || next.iter().any(|e: &Entry| e.endpoint == ep) {
                continue;
            }
            match self.entries.iter().position(|e| e.endpoint == ep) {
                Some(i) => next.push(self.entries.swap_remove(i)),
                None => next.push(Entry {
                    endpoint: ep,
                    failures: 0,
                    next_attempt: now,
                    state: EndpointState::Pending,
                }),
            }
        }
        self.entries = next;
    }

    pub fn statuses(&self) -> Vec<EndpointStatus> {
        self.entries
            .iter()
            .map(|e| EndpointStatus {
                endpoint: e.endpoint.clone(),
                state: e.state.clone(),
            })
            .collect()
    }

    /// Checks which endpoints are already online and tries `adb connect` on those that
    /// are not and whose backoff has elapsed.
    pub async fn tick(&mut self, now: Instant) -> Vec<EndpointStatus> {
        let online: Vec<String> = match self.runner.run(&["devices", "-l"]).await {
            Ok(o) if o.success() => parse_devices(&o.stdout)
                .into_iter()
                .filter(|d| d.state == DeviceState::Device)
                .map(|d| d.serial)
                .collect(),
            _ => Vec::new(),
        };
        for e in &mut self.entries {
            if online.contains(&e.endpoint) {
                e.failures = 0;
                e.state = EndpointState::Connected;
                continue;
            }
            if now < e.next_attempt {
                continue;
            }
            let result = match self.runner.run(&["connect", &e.endpoint]).await {
                Ok(o) => {
                    let msg = o.message();
                    let low = msg.to_lowercase();
                    let ok = o.success()
                        && (low.contains("connected to") || low.contains("already connected"))
                        && !low.contains("cannot")
                        && !low.contains("failed");
                    if ok {
                        Ok(())
                    } else {
                        Err(if msg.is_empty() {
                            "connect failed".to_string()
                        } else {
                            msg
                        })
                    }
                }
                Err(err) => Err(err.to_string()),
            };
            match result {
                Ok(()) => {
                    e.failures = 0;
                    e.next_attempt = now;
                    e.state = EndpointState::Connected;
                }
                Err(error) => {
                    e.failures += 1;
                    let retry_in = backoff_delay(e.failures);
                    e.next_attempt = now + retry_in;
                    e.state = EndpointState::Failed {
                        error,
                        attempts: e.failures,
                        retry_in,
                    };
                }
            }
        }
        self.statuses()
    }
}

/// Background auto-connector.
pub struct WifiAdb {
    core: Arc<Mutex<WifiCore>>,
    rx: watch::Receiver<Vec<EndpointStatus>>,
    worker: Worker,
}

impl WifiAdb {
    /// Spawns the loop, polling every `poll` (backoff is enforced per endpoint).
    pub fn spawn(runner: Arc<dyn CommandRunner>, endpoints: Vec<String>, poll: Duration) -> Self {
        let core = Arc::new(Mutex::new(WifiCore::new(runner, endpoints)));
        let (tx, rx) = watch::channel(core.try_lock().map(|c| c.statuses()).unwrap_or_default());
        let (stop_tx, mut stop_rx) = watch::channel(false);
        let task_core = core.clone();
        let join = tokio::spawn(async move {
            let mut ticker = tokio::time::interval(poll);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = stop_rx.changed() => break,
                    _ = ticker.tick() => {
                        let new = task_core.lock().await.tick(Instant::now()).await;
                        tx.send_if_modified(|cur| {
                            if *cur != new { *cur = new; true } else { false }
                        });
                    }
                }
            }
        });
        Self {
            core,
            rx,
            worker: Worker::new(stop_tx, join),
        }
    }

    pub fn snapshot(&self) -> Vec<EndpointStatus> {
        self.rx.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<Vec<EndpointStatus>> {
        self.rx.clone()
    }

    pub async fn set_endpoints(&self, endpoints: Vec<String>) {
        self.core
            .lock()
            .await
            .set_endpoints(endpoints, Instant::now());
    }

    pub async fn stop(self) {
        self.worker.stop().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adb::runner::{FakeRunner, Output};
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn backoff_schedule() {
        let secs: Vec<u64> = (1..=9).map(|n| backoff_delay(n).as_secs()).collect();
        assert_eq!(secs, vec![2, 4, 8, 16, 32, 60, 60, 60, 60]);
        assert_eq!(backoff_delay(0).as_secs(), 2);
        assert_eq!(backoff_delay(u32::MAX).as_secs(), 60);
    }

    fn fake(up: Arc<AtomicBool>) -> Arc<FakeRunner> {
        Arc::new(FakeRunner::new(move |a| {
            let a: Vec<&str> = a.iter().map(String::as_str).collect();
            Ok(match a.as_slice() {
                ["devices", "-l"] => Output::ok(if up.load(Ordering::SeqCst) {
                    "List of devices attached\n10.0.0.5:5555 device model:X\n"
                } else {
                    "List of devices attached\n"
                }),
                ["connect", ep] => {
                    if up.load(Ordering::SeqCst) {
                        Output::ok(format!("connected to {ep}"))
                    } else {
                        Output::ok(format!("cannot connect to {ep}: timed out (10060)"))
                    }
                }
                _ => Output::fail("?"),
            })
        }))
    }

    #[tokio::test]
    async fn retries_with_backoff_then_connects() {
        let up = Arc::new(AtomicBool::new(false));
        let r = fake(up.clone());
        let mut core = WifiCore::new(
            r.clone(),
            vec!["10.0.0.5:5555".into(), " ".into(), "10.0.0.5:5555".into()],
        );
        assert_eq!(core.statuses().len(), 1);
        let t0 = Instant::now();

        let s = core.tick(t0).await;
        assert!(
            matches!(&s[0].state, EndpointState::Failed { attempts: 1, retry_in, .. } if retry_in.as_secs() == 2)
        );
        assert_eq!(r.count(&["connect"]), 1);

        // too early: no new attempt
        core.tick(t0 + Duration::from_secs(1)).await;
        assert_eq!(r.count(&["connect"]), 1);

        // due: second attempt, 4 s delay
        let s = core.tick(t0 + Duration::from_secs(2)).await;
        assert!(
            matches!(&s[0].state, EndpointState::Failed { attempts: 2, retry_in, .. } if retry_in.as_secs() == 4)
        );
        assert_eq!(r.count(&["connect"]), 2);

        core.tick(t0 + Duration::from_secs(5)).await;
        assert_eq!(r.count(&["connect"]), 2);

        up.store(true, Ordering::SeqCst);
        let s = core.tick(t0 + Duration::from_secs(6)).await;
        assert_eq!(s[0].state, EndpointState::Connected);
        // already online: no further connect calls
        core.tick(t0 + Duration::from_secs(100)).await;
        assert_eq!(r.count(&["connect"]), 2);

        // drops again: immediate retry with reset backoff
        up.store(false, Ordering::SeqCst);
        let s = core.tick(t0 + Duration::from_secs(101)).await;
        assert!(matches!(
            &s[0].state,
            EndpointState::Failed { attempts: 1, .. }
        ));
    }

    #[tokio::test]
    async fn set_endpoints_keeps_state() {
        let up = Arc::new(AtomicBool::new(false));
        let r = fake(up);
        let mut core = WifiCore::new(r, vec!["a:1".into()]);
        let t0 = Instant::now();
        core.tick(t0).await;
        core.set_endpoints(vec!["b:2".into(), "a:1".into()], t0);
        let s = core.statuses();
        assert_eq!(s[0].state, EndpointState::Pending);
        assert!(matches!(
            s[1].state,
            EndpointState::Failed { attempts: 1, .. }
        ));
    }

    #[tokio::test]
    async fn background_loop() {
        let up = Arc::new(AtomicBool::new(true));
        let w = WifiAdb::spawn(
            fake(up),
            vec!["10.0.0.5:5555".into()],
            Duration::from_millis(10),
        );
        let mut rx = w.subscribe();
        tokio::time::timeout(
            Duration::from_secs(2),
            rx.wait_for(|v| {
                v.first()
                    .is_some_and(|e| e.state == EndpointState::Connected)
            }),
        )
        .await
        .unwrap()
        .unwrap();
        tokio::time::timeout(Duration::from_secs(2), w.stop())
            .await
            .unwrap();
    }
}
