//! Pure helpers: rate/percent math and interface/disk filtering.
//! No I/O here so everything is unit-testable.

use std::collections::HashMap;
use std::time::Duration;

/// Bytes per second from two monotonically increasing counters.
///
/// Returns 0 when the counter went backwards (wrap/reset/adapter re-created)
/// or when `elapsed` is zero.
pub fn rate_bps(prev: u64, cur: u64, elapsed: Duration) -> f64 {
    let secs = elapsed.as_secs_f64();
    if cur < prev || secs <= 0.0 {
        return 0.0;
    }
    (cur - prev) as f64 / secs
}

/// `used / total * 100`, clamped to `0..=100`; 0 when `total` is 0.
pub fn percent(used: f64, total: f64) -> f64 {
    if total <= 0.0 || !used.is_finite() || !total.is_finite() {
        return 0.0;
    }
    (used / total * 100.0).clamp(0.0, 100.0)
}

/// Keeps a CPU percentage inside `0..=100` (NaN -> 0).
pub fn clamp_pct(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(0.0, 100.0)
    }
}

/// Plain description of a network interface (decoupled from sysinfo).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetInput {
    pub name: String,
    pub rx_total: u64,
    pub tx_total: u64,
    /// Operational state is up (or unknown-but-usable).
    pub up: bool,
    pub loopback: bool,
}

/// Plain description of a disk/volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskInput {
    pub name: String,
    pub mount: String,
    pub total: u64,
    pub available: u64,
    pub removable: bool,
    pub read_total: u64,
    pub write_total: u64,
}

/// Interfaces worth reporting: up and not loopback.
pub fn keep_iface(n: &NetInput) -> bool {
    n.up && !n.loopback && !is_loopback_name(&n.name)
}

fn is_loopback_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l == "lo" || l.contains("loopback")
}

/// Disks worth reporting: not removable, with a non-zero size.
pub fn keep_disk(d: &DiskInput) -> bool {
    !d.removable && d.total > 0
}

/// Short display name for a volume: `C:\` -> `C:`, otherwise the device name
/// (or the mount point when the name is empty).
pub fn disk_label(name: &str, mount: &str) -> String {
    let m = mount.trim_end_matches(['\\', '/']);
    if m.len() == 2 && m.ends_with(':') {
        return m.to_string();
    }
    if name.is_empty() {
        mount.to_string()
    } else {
        name.to_string()
    }
}

/// Remembers the previous cumulative counters per key and turns them into
/// `(read_bps, write_bps)` pairs. The first observation of a key yields zeros.
#[derive(Debug, Default)]
pub struct RateTracker {
    prev: HashMap<String, (u64, u64)>,
}

impl RateTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records `(a, b)` for `key`; returns rates of both counters since the last call.
    pub fn update(&mut self, key: &str, a: u64, b: u64, elapsed: Duration) -> (f64, f64) {
        let rates = match self.prev.get(key) {
            Some(&(pa, pb)) => (rate_bps(pa, a, elapsed), rate_bps(pb, b, elapsed)),
            None => (0.0, 0.0),
        };
        self.prev.insert(key.to_string(), (a, b));
        rates
    }

    /// Forgets keys not in `alive` (vanished interfaces/disks).
    pub fn retain(&mut self, alive: &[String]) {
        self.prev.retain(|k, _| alive.iter().any(|a| a == k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    #[test]
    fn rate_basic() {
        assert_eq!(rate_bps(100, 1100, S), 1000.0);
        assert_eq!(rate_bps(0, 500, Duration::from_millis(500)), 1000.0);
    }

    #[test]
    fn rate_edge_cases() {
        assert_eq!(rate_bps(1000, 10, S), 0.0, "counter reset");
        assert_eq!(rate_bps(u64::MAX, 3, S), 0.0, "wrap");
        assert_eq!(rate_bps(1, 100, Duration::ZERO), 0.0, "zero elapsed");
        assert_eq!(rate_bps(5, 5, S), 0.0);
    }

    #[test]
    fn percent_cases() {
        assert_eq!(percent(50.0, 100.0), 50.0);
        assert_eq!(percent(1.0, 0.0), 0.0);
        assert_eq!(percent(200.0, 100.0), 100.0);
        assert_eq!(percent(-5.0, 100.0), 0.0);
        assert_eq!(percent(f64::NAN, 100.0), 0.0);
        assert_eq!(clamp_pct(f64::NAN), 0.0);
        assert_eq!(clamp_pct(120.0), 100.0);
    }

    fn net(name: &str, up: bool, loopback: bool) -> NetInput {
        NetInput {
            name: name.into(),
            rx_total: 0,
            tx_total: 0,
            up,
            loopback,
        }
    }

    #[test]
    fn iface_filter() {
        assert!(keep_iface(&net("Ethernet", true, false)));
        assert!(!keep_iface(&net("Ethernet", false, false)));
        assert!(!keep_iface(&net("x", true, true)));
        assert!(!keep_iface(&net(
            "Loopback Pseudo-Interface 1",
            true,
            false
        )));
        assert!(!keep_iface(&net("lo", true, false)));
    }

    fn disk(removable: bool, total: u64) -> DiskInput {
        DiskInput {
            name: "n".into(),
            mount: "C:\\".into(),
            total,
            available: 0,
            removable,
            read_total: 0,
            write_total: 0,
        }
    }

    #[test]
    fn disk_filter_and_label() {
        assert!(keep_disk(&disk(false, 10)));
        assert!(!keep_disk(&disk(true, 10)));
        assert!(!keep_disk(&disk(false, 0)));
        assert_eq!(disk_label("Windows", "C:\\"), "C:");
        assert_eq!(disk_label("sda1", "/"), "sda1");
        assert_eq!(disk_label("", "/data"), "/data");
    }

    #[test]
    fn tracker_first_zero_then_rates_and_reset() {
        let mut t = RateTracker::new();
        assert_eq!(t.update("a", 100, 100, S), (0.0, 0.0));
        assert_eq!(t.update("a", 300, 100, S), (200.0, 0.0));
        assert_eq!(t.update("a", 10, 50, S), (0.0, 0.0));
        t.retain(&[]);
        assert_eq!(t.update("a", 999, 999, S), (0.0, 0.0));
    }
}
