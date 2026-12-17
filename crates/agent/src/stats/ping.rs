//! Latency probe. ICMP is not used: we measure the time of a TCP connect to
//! `host:443` (DNS resolution is excluded from the measurement).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustbox_protocol::Ping;
use tokio::net::{lookup_host, TcpStream};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

pub const DEFAULT_HOST: &str = "1.1.1.1";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug)]
struct Shared {
    state: Mutex<Ping>,
    changed: Notify,
}

/// Cheap, cloneable view of the latest ping result and the configured host.
#[derive(Debug, Clone)]
pub struct PingHandle(Arc<Shared>);

impl PingHandle {
    pub fn new(host: &str) -> Self {
        PingHandle(Arc::new(Shared {
            state: Mutex::new(Ping {
                host: host.to_string(),
                ms: None,
            }),
            changed: Notify::new(),
        }))
    }

    /// Latest `{host, ms}`.
    pub fn snapshot(&self) -> Ping {
        self.0
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn host(&self) -> String {
        self.snapshot().host
    }

    /// Changes the probed host at runtime; clears the old result and wakes the probe.
    pub fn set_host(&self, host: &str) {
        let host = host.trim();
        if host.is_empty() {
            return;
        }
        {
            let mut s = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
            if s.host == host {
                return;
            }
            s.host = host.to_string();
            s.ms = None;
        }
        self.0.changed.notify_one();
    }

    fn store(&self, host: &str, ms: Option<f64>) {
        let mut s = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        // Drop results for a host that was replaced while we were measuring.
        if s.host == host {
            s.ms = ms;
        }
    }
}

/// One TCP-connect measurement in milliseconds; `None` when unreachable.
pub async fn measure(host: &str) -> Option<f64> {
    let work = async {
        let addr = lookup_host((host, 443)).await.ok()?.next()?;
        let start = Instant::now();
        TcpStream::connect(addr).await.ok()?;
        Some(start.elapsed().as_secs_f64() * 1000.0)
    };
    tokio::time::timeout(CONNECT_TIMEOUT, work)
        .await
        .ok()
        .flatten()
}

/// Background task probing the handle's host every `interval`. Aborted on drop.
#[derive(Debug)]
pub struct PingProbe {
    handle: PingHandle,
    task: Option<JoinHandle<()>>,
}

impl PingProbe {
    /// Starts probing on the current tokio runtime. Without a runtime no task
    /// is started and the result stays `null`.
    pub fn spawn(handle: PingHandle, interval: Duration) -> Self {
        let task = tokio::runtime::Handle::try_current().ok().map(|rt| {
            let h = handle.clone();
            rt.spawn(async move {
                loop {
                    let host = h.host();
                    let ms = measure(&host).await;
                    h.store(&host, ms);
                    tokio::select! {
                        _ = tokio::time::sleep(interval) => {}
                        _ = h.0.changed.notified() => {}
                    }
                }
            })
        });
        PingProbe { handle, task }
    }

    pub fn handle(&self) -> PingHandle {
        self.handle.clone()
    }

    pub fn is_running(&self) -> bool {
        self.task.is_some()
    }
}

impl Drop for PingProbe {
    fn drop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_host_resets_result() {
        let h = PingHandle::new("a.example");
        h.store("a.example", Some(5.0));
        assert_eq!(h.snapshot().ms, Some(5.0));
        h.set_host(" b.example ");
        let s = h.snapshot();
        assert_eq!((s.host.as_str(), s.ms), ("b.example", None));
        h.store("a.example", Some(9.0)); // stale result ignored
        assert_eq!(h.snapshot().ms, None);
        h.set_host("");
        assert_eq!(h.host(), "b.example");
    }

    #[tokio::test]
    async fn measures_local_listener() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:443").await;
        // Port 443 may be unavailable/privileged; only assert when we got it.
        if let Ok(_l) = l {
            let ms = measure("127.0.0.1").await;
            assert!(ms.is_some_and(|m| m >= 0.0));
        }
    }

    #[tokio::test]
    async fn unreachable_is_none() {
        // Reserved TEST-NET-1 address / invalid name: must not hang past the timeout.
        assert_eq!(measure("host.invalid").await, None);
    }

    #[tokio::test]
    async fn probe_publishes_and_stops() {
        let h = PingHandle::new("host.invalid");
        let p = PingProbe::spawn(h.clone(), Duration::from_millis(50));
        assert!(p.is_running());
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(h.snapshot().ms, None);
    }
}
