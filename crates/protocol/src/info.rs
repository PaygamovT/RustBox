//! `GET /api/info` payload (also SSE `hello`).

use serde::{Deserialize, Serialize};

use crate::consts::{DEFAULT_LAN_PORT, DEFAULT_USB_PORT};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    /// Protocol version of the agent; 1 when absent (v1 agents).
    pub protocol: u32,
    pub version: String,
    /// `windows`, `linux` or `macos`.
    pub os: String,
    pub pc: String,
    pub config_rev: u64,
    pub usb_port: u16,
    pub lan_port: u16,
}

impl Default for Info {
    fn default() -> Self {
        Info {
            protocol: 1,
            version: String::new(),
            os: String::new(),
            pc: String::new(),
            config_rev: 0,
            usb_port: DEFAULT_USB_PORT,
            lan_port: DEFAULT_LAN_PORT,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_defaults() {
        let i = Info {
            protocol: 2,
            version: "0.1.0".into(),
            os: "windows".into(),
            pc: "DESKTOP-X".into(),
            config_rev: 3,
            usb_port: 8767,
            lan_port: 8766,
        };
        let s = serde_json::to_string(&i).unwrap();
        assert_eq!(serde_json::from_str::<Info>(&s).unwrap(), i);
        let d: Info = serde_json::from_str(r#"{"pc":"a","extra":1}"#).unwrap();
        assert_eq!(d.pc, "a");
        assert_eq!(d.usb_port, 8767);
        assert_eq!(d.lan_port, 8766);
        assert_eq!(d.protocol, 1);
        let v2: Info = serde_json::from_str(r#"{"protocol":2}"#).unwrap();
        assert_eq!(v2.protocol, 2);
    }
}
