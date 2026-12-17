//! PC statistics collection (CPU, RAM, disks, network, ping, uptime).
//!
//! `Sampler` is stateful: rates are computed from the counters of the previous
//! `sample()` call and the real elapsed time. The first sample reports 0 rates.

pub mod calc;
pub mod ping;

use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustbox_protocol::{Cpu, Disk, Net, NetIface, Ram, State};
use sysinfo::{DiskRefreshKind, Disks, InterfaceOperationalState, Networks, System};

use calc::{DiskInput, NetInput, RateTracker};
pub use ping::{PingHandle, PingProbe};

/// Default interval between ping measurements.
pub const PING_INTERVAL: Duration = Duration::from_secs(3);

pub struct Sampler {
    sys: Option<System>,
    disks: Option<Disks>,
    nets: Option<Networks>,
    disk_rates: RateTracker,
    net_rates: RateTracker,
    last: Option<Instant>,
    ev: u64,
    ping: PingHandle,
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler {
    /// Sampler with a default (never-started) ping handle on `1.1.1.1`.
    pub fn new() -> Self {
        Self::with_ping(PingHandle::new(ping::DEFAULT_HOST))
    }

    /// Sampler embedding the latest result of `ping`.
    pub fn with_ping(ping: PingHandle) -> Self {
        let mut sys = System::new().ok();
        if let Some(s) = sys.as_mut() {
            // Prime CPU counters so the first real sample has a baseline.
            s.refresh_cpu_all();
        }
        Sampler {
            sys,
            disks: Disks::new().ok(),
            nets: Networks::new().ok(),
            disk_rates: RateTracker::new(),
            net_rates: RateTracker::new(),
            last: None,
            ev: 0,
            ping,
        }
    }

    pub fn ping_handle(&self) -> PingHandle {
        self.ping.clone()
    }

    /// Takes a full snapshot. Rates are 0 on the first call.
    pub fn sample(&mut self) -> State {
        let now = Instant::now();
        let elapsed = self.last.map(|l| now.duration_since(l)).unwrap_or_default();
        self.last = Some(now);
        self.ev += 1;

        let (cpu, ram) = self.sample_cpu_ram();
        let disks = self.sample_disks(elapsed);
        let net = self.sample_net(elapsed);

        State {
            ev: self.ev,
            t: unix_ms(),
            cpu,
            ram,
            disks,
            net,
            ping: self.ping.snapshot(),
            uptime_s: System::uptime().unwrap_or(0),
        }
    }

    fn sample_cpu_ram(&mut self) -> (Cpu, Ram) {
        let Some(sys) = self.sys.as_mut() else {
            return (Cpu::default(), Ram::default());
        };
        sys.refresh_cpu_usage();
        sys.refresh_cpu_frequency();
        sys.refresh_memory();

        let cores: Vec<f64> = sys
            .cpus()
            .iter()
            .map(|c| calc::clamp_pct(f64::from(c.usage())))
            .collect();
        let total = if cores.is_empty() {
            0.0
        } else {
            calc::clamp_pct(cores.iter().sum::<f64>() / cores.len() as f64)
        };
        let freq_mhz = sys
            .cpus()
            .iter()
            .map(|c| c.frequency())
            .max()
            .filter(|&f| f > 0);

        let used = sys.used_memory();
        let total_mem = sys.total_memory();
        (
            Cpu {
                total,
                cores,
                freq_mhz,
                temp_c: None,
            },
            Ram {
                used,
                total: total_mem,
                percent: calc::percent(used as f64, total_mem as f64),
            },
        )
    }

    fn sample_disks(&mut self, elapsed: Duration) -> Vec<Disk> {
        let Some(disks) = self.disks.as_mut() else {
            return Vec::new();
        };
        disks.refresh_specifics(
            true,
            DiskRefreshKind::nothing().with_storage().with_io_usage(),
        );
        let inputs: Vec<DiskInput> = disks
            .iter()
            .map(|d| {
                let u = d.usage();
                DiskInput {
                    name: d.name().to_string_lossy().into_owned(),
                    mount: d.mount_point().to_string_lossy().into_owned(),
                    total: d.total_space(),
                    available: d.available_space(),
                    removable: d.is_removable(),
                    read_total: u.total_read_bytes,
                    write_total: u.total_written_bytes,
                }
            })
            .collect();
        build_disks(&inputs, &mut self.disk_rates, elapsed)
    }

    fn sample_net(&mut self, elapsed: Duration) -> Net {
        let Some(nets) = self.nets.as_mut() else {
            return Net::default();
        };
        nets.refresh(true);
        let inputs: Vec<NetInput> = nets
            .iter()
            .map(|(name, d)| NetInput {
                name: name.to_string_lossy().into_owned(),
                rx_total: d.total_received(),
                tx_total: d.total_transmitted(),
                up: matches!(
                    d.operational_state(),
                    InterfaceOperationalState::Up | InterfaceOperationalState::Unknown
                ),
                loopback: d.ip_networks().iter().any(|ip| ip.addr.is_loopback()),
            })
            .collect();
        build_net(&inputs, &mut self.net_rates, elapsed)
    }
}

/// Turns filtered disk inputs into protocol disks (pure, testable).
pub fn build_disks(inputs: &[DiskInput], rates: &mut RateTracker, elapsed: Duration) -> Vec<Disk> {
    let kept: Vec<&DiskInput> = inputs.iter().filter(|d| calc::keep_disk(d)).collect();
    let keys: Vec<String> = kept.iter().map(|d| d.mount.clone()).collect();
    rates.retain(&keys);
    let mut out: Vec<Disk> = kept
        .into_iter()
        .map(|d| {
            let (read_bps, write_bps) =
                rates.update(&d.mount, d.read_total, d.write_total, elapsed);
            let used = d.total.saturating_sub(d.available) as f64;
            Disk {
                name: calc::disk_label(&d.name, &d.mount),
                mount: d.mount.clone(),
                used,
                total: d.total as f64,
                percent: calc::percent(used, d.total as f64),
                read_bps,
                write_bps,
            }
        })
        .collect();
    out.sort_by(|a, b| a.mount.cmp(&b.mount));
    out
}

/// Turns interface inputs into protocol `Net` with totals (pure, testable).
pub fn build_net(inputs: &[NetInput], rates: &mut RateTracker, elapsed: Duration) -> Net {
    let kept: Vec<&NetInput> = inputs.iter().filter(|n| calc::keep_iface(n)).collect();
    let keys: Vec<String> = kept.iter().map(|n| n.name.clone()).collect();
    rates.retain(&keys);
    let mut ifaces: Vec<NetIface> = kept
        .into_iter()
        .map(|n| {
            let (down_bps, up_bps) = rates.update(&n.name, n.rx_total, n.tx_total, elapsed);
            NetIface {
                name: n.name.clone(),
                down_bps,
                up_bps,
            }
        })
        .collect();
    ifaces.sort_by(|a, b| a.name.cmp(&b.name));
    Net {
        down_bps: ifaces.iter().map(|i| i.down_bps).sum(),
        up_bps: ifaces.iter().map(|i| i.up_bps).sum(),
        ifaces,
    }
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Thread-safe sampler for the server (`fn sample(&self) -> State`) that also
/// owns the background ping probe. The integrator adds `impl StatsSource`.
pub struct SystemStats {
    sampler: Mutex<Sampler>,
    ping: PingHandle,
    _probe: PingProbe,
}

impl SystemStats {
    /// Default host `1.1.1.1`. Starts the ping probe if a tokio runtime is current.
    pub fn new() -> Self {
        Self::with_host(ping::DEFAULT_HOST)
    }

    pub fn with_host(host: &str) -> Self {
        let handle = PingHandle::new(host);
        let probe = PingProbe::spawn(handle.clone(), PING_INTERVAL);
        SystemStats {
            sampler: Mutex::new(Sampler::with_ping(handle.clone())),
            ping: handle,
            _probe: probe,
        }
    }

    /// Changes the ping target at runtime.
    pub fn set_ping_host(&self, host: &str) {
        self.ping.set_host(host);
    }

    pub fn sample(&self) -> State {
        self.sampler
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sample()
    }
}

impl Default for SystemStats {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    fn n(name: &str, rx: u64, tx: u64, up: bool) -> NetInput {
        NetInput {
            name: name.into(),
            rx_total: rx,
            tx_total: tx,
            up,
            loopback: false,
        }
    }

    #[test]
    fn net_totals_and_filtering() {
        let mut r = RateTracker::new();
        let first = build_net(&[n("A", 0, 0, true), n("B", 0, 0, false)], &mut r, S);
        assert_eq!(first.ifaces.len(), 1);
        assert_eq!(first.down_bps, 0.0);
        let second = build_net(
            &[
                n("A", 1000, 200, true),
                n("B", 5000, 5000, false),
                n("C", 10, 10, true),
            ],
            &mut r,
            S,
        );
        assert_eq!(second.ifaces.len(), 2);
        assert_eq!(second.down_bps, 1000.0); // C is new -> 0
        assert_eq!(second.up_bps, 200.0);
    }

    #[test]
    fn disks_built() {
        let d = |m: &str, rem: bool, rd: u64| DiskInput {
            name: "x".into(),
            mount: m.into(),
            total: 1000,
            available: 250,
            removable: rem,
            read_total: rd,
            write_total: 0,
        };
        let mut r = RateTracker::new();
        let a = build_disks(&[d("C:\\", false, 0), d("E:\\", true, 0)], &mut r, S);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].name, "C:");
        assert_eq!(a[0].used, 750.0);
        assert_eq!(a[0].percent, 75.0);
        let b = build_disks(&[d("C:\\", false, 4096)], &mut r, S);
        assert_eq!(b[0].read_bps, 4096.0);
    }

    #[test]
    fn real_samples_are_sane() {
        let mut s = Sampler::new();
        let a = s.sample();
        assert_eq!(a.net.down_bps, 0.0);
        assert!(a
            .disks
            .iter()
            .all(|d| d.read_bps == 0.0 && d.write_bps == 0.0));
        std::thread::sleep(Duration::from_millis(1100));
        let b = s.sample();
        assert_eq!(b.ev, a.ev + 1);
        assert!(b.t >= a.t);
        assert!(!b.cpu.cores.is_empty());
        assert!((0.0..=100.0).contains(&b.cpu.total));
        assert!(b.cpu.cores.iter().all(|c| (0.0..=100.0).contains(c)));
        assert!(b.ram.total > 0 && b.ram.used <= b.ram.total);
        assert!((0.0..=100.0).contains(&b.ram.percent));
        assert!(!b.disks.is_empty());
        for d in &b.disks {
            assert!(d.total > 0.0 && d.used <= d.total);
            assert!((0.0..=100.0).contains(&d.percent));
            assert!(d.read_bps >= 0.0 && d.write_bps >= 0.0);
        }
        assert!(b.net.down_bps >= 0.0 && b.net.up_bps >= 0.0);
        assert!(b
            .net
            .ifaces
            .iter()
            .all(|i| i.down_bps >= 0.0 && i.up_bps >= 0.0));
        assert!(b.uptime_s > 0);
        assert_eq!(b.ping.host, "1.1.1.1");
        serde_json::to_string(&b).unwrap();
    }

    #[tokio::test]
    async fn system_stats_ping_host_runtime() {
        let st = SystemStats::with_host("host.invalid");
        st.set_ping_host("other.invalid");
        let s = st.sample();
        assert_eq!(s.ping.host, "other.invalid");
        assert_eq!(s.ping.ms, None);
    }
}
