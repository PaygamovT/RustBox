//! `State`: system statistics snapshot (`GET /api/state`, SSE `stats`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cpu {
    pub total: f64,
    pub cores: Vec<f64>,
    pub freq_mhz: Option<u64>,
    pub temp_c: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ram {
    pub used: u64,
    pub total: u64,
    pub percent: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Disk {
    pub name: String,
    pub mount: String,
    pub used: f64,
    pub total: f64,
    pub percent: f64,
    pub read_bps: f64,
    pub write_bps: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetIface {
    pub name: String,
    pub down_bps: f64,
    pub up_bps: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Net {
    pub down_bps: f64,
    pub up_bps: f64,
    pub ifaces: Vec<NetIface>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ping {
    pub host: String,
    /// `None` (JSON `null`) when unreachable.
    pub ms: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Monotonically increasing event counter.
    pub ev: u64,
    /// Unix ms on the PC.
    pub t: u64,
    pub cpu: Cpu,
    pub ram: Ram,
    pub disks: Vec<Disk>,
    pub net: Net,
    pub ping: Ping,
    pub uptime_s: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> State {
        State {
            ev: 1042,
            t: 1_760_000_000_000,
            cpu: Cpu {
                total: 23.5,
                cores: vec![12.0, 30.1],
                freq_mhz: Some(3600),
                temp_c: None,
            },
            ram: Ram {
                used: 8_589_934_592,
                total: 17_179_869_184,
                percent: 50.0,
            },
            disks: vec![Disk {
                name: "C:".into(),
                mount: "C:\\".into(),
                used: 1.0e11,
                total: 5.0e11,
                percent: 20.0,
                read_bps: 0.0,
                write_bps: 0.0,
            }],
            net: Net {
                down_bps: 120000.0,
                up_bps: 8000.0,
                ifaces: vec![NetIface {
                    name: "Ethernet".into(),
                    down_bps: 0.0,
                    up_bps: 0.0,
                }],
            },
            ping: Ping {
                host: "1.1.1.1".into(),
                ms: Some(14.2),
            },
            uptime_s: 12345,
        }
    }

    #[test]
    fn round_trip() {
        let s = sample();
        let j = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<State>(&j).unwrap(), s);
    }

    #[test]
    fn parses_doc_example_and_null_ping() {
        let j = r#"{"ev":1,"t":2,"cpu":{"total":1.5,"cores":[1.0],"freq_mhz":3600,"temp_c":null},
          "ram":{"used":1,"total":2,"percent":50.0},
          "disks":[{"name":"C:","mount":"C:\\","used":1.0e11,"total":5.0e11,"percent":20.0,"read_bps":0,"write_bps":0}],
          "net":{"down_bps":120000,"up_bps":8000,"ifaces":[]},
          "ping":{"host":"1.1.1.1","ms":null},"uptime_s":5,"future":true}"#;
        let s: State = serde_json::from_str(j).unwrap();
        assert_eq!(s.ping.ms, None);
        assert_eq!(s.disks[0].used, 1.0e11);
    }

    #[test]
    fn missing_fields_default() {
        let s: State = serde_json::from_str("{}").unwrap();
        assert_eq!(s, State::default());
    }
}
