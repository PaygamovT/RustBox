//! Synthetic data for `--demo` (no agent needed) and for screenshots.

use rustbox_protocol::{builtin_templates, Config, Cpu, Disk, Net, NetIface, Ping, Ram, State};

/// Config with the first three built-in templates as pages.
pub fn demo_config() -> Config {
    Config {
        pages: builtin_templates()
            .iter()
            .take(3)
            .map(|t| t.to_page(&t.id))
            .collect(),
        ..Config::default()
    }
}

/// Page with a clock, a stat and a `demo-counter` (`--demo-counter` screenshots).
pub fn demo_counter_config() -> Config {
    use rustbox_protocol::{Page, Widget};
    let w = |id: &str, kind: &str, x, y, w, h| Widget {
        id: id.into(),
        kind: kind.into(),
        x,
        y,
        w,
        h,
        ..Widget::default()
    };
    Config {
        pages: vec![Page {
            id: "platform".into(),
            title: "Platform".into(),
            widgets: vec![
                w("c", "clock", 0, 0, 3, 2),
                w("s", "stat", 3, 0, 3, 2),
                w("d", "demo-counter", 0, 2, 3, 2),
                w("x", "weather", 3, 2, 3, 2),
            ],
            ..Page::default()
        }],
        ..Config::default()
    }
}

/// Feed event of the built-in `demo` provider with counter `n` (fake agent).
pub fn demo_feed(n: i64, t_ms: i64) -> rustbox_protocol::FeedEvent {
    rustbox_protocol::FeedEvent {
        id: "demo".into(),
        rev: n as u64 + 1,
        t: t_ms,
        data: serde_json::json!({ "n": n, "t": t_ms }),
        ..Default::default()
    }
}

/// A smoothly varying state at time `t` seconds; `ev` increments once per second.
pub fn demo_state(t: f64) -> State {
    let wave = |period: f64, phase: f64, lo: f64, hi: f64| {
        lo + (hi - lo) * (0.5 + 0.5 * ((t / period + phase) * std::f64::consts::TAU).sin())
    };
    let ram_total = 16u64 * 1024 * 1024 * 1024;
    let ram_pct = wave(37.0, 0.3, 40.0, 68.0);
    let down = wave(9.0, 0.1, 20_000.0, 3_500_000.0);
    let up = wave(13.0, 0.6, 5_000.0, 400_000.0);
    State {
        ev: t.floor() as u64,
        t: 1_760_000_000_000 + (t * 1000.0) as u64,
        cpu: Cpu {
            total: wave(11.0, 0.0, 8.0, 92.0),
            cores: vec![],
            freq_mhz: Some(3600),
            temp_c: Some(wave(30.0, 0.2, 45.0, 66.0)),
        },
        ram: Ram {
            used: (ram_total as f64 * ram_pct / 100.0) as u64,
            total: ram_total,
            percent: ram_pct,
        },
        disks: vec![
            Disk {
                name: "C:".into(),
                mount: "C:\\".into(),
                used: 1.0e11,
                total: 5.0e11,
                percent: 20.0,
                read_bps: 0.0,
                write_bps: 0.0,
            },
            Disk {
                name: "D:".into(),
                mount: "D:\\".into(),
                used: 7.5e11,
                total: 1.0e12,
                percent: 75.0,
                read_bps: 0.0,
                write_bps: 0.0,
            },
        ],
        net: Net {
            down_bps: down,
            up_bps: up,
            ifaces: vec![NetIface {
                name: "Ethernet".into(),
                down_bps: down,
                up_bps: up,
            }],
        },
        ping: Ping {
            host: "1.1.1.1".into(),
            ms: Some(wave(17.0, 0.4, 9.0, 31.0)),
        },
        uptime_s: 12_345 + t as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_config_is_valid() {
        let c = demo_config();
        assert!(c.pages.len() >= 2);
        assert!(c.validate().is_ok(), "{:?}", c.validate());
    }

    #[test]
    fn demo_state_in_range() {
        for i in 0..200 {
            let s = demo_state(i as f64);
            assert!((0.0..=100.0).contains(&s.cpu.total));
            assert!((0.0..=100.0).contains(&s.ram.percent));
            assert!(s.net.down_bps >= 0.0);
        }
        assert_ne!(demo_state(1.0).ev, demo_state(2.0).ev);
    }
}
