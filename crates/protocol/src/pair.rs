//! Pairing payloads.

use serde::{Deserialize, Serialize};

use crate::consts::DEFAULT_LAN_PORT;

/// `POST /api/pair/start` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PairStart {
    pub enabled: bool,
    pub pc: String,
    pub hosts: Vec<String>,
    pub port: u16,
    /// Unix ms.
    pub expires_at: u64,
    pub attempt: u32,
    /// `AB-12-CD`, first 6 hex chars of the cert fingerprint.
    pub check: String,
    pub code: String,
    pub link: String,
    /// SVG markup of the QR code.
    pub qr: String,
}

impl Default for PairStart {
    fn default() -> Self {
        PairStart {
            enabled: false,
            pc: String::new(),
            hosts: Vec::new(),
            port: DEFAULT_LAN_PORT,
            expires_at: 0,
            attempt: 0,
            check: String::new(),
            code: String::new(),
            link: String::new(),
            qr: String::new(),
        }
    }
}

/// `GET /api/pair` response, stored by the phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PairData {
    pub pc: String,
    pub hosts: Vec<String>,
    pub port: u16,
    /// SHA-256 hex of the LAN certificate.
    pub fingerprint: String,
    /// 64 hex chars.
    pub key: String,
}

impl Default for PairData {
    fn default() -> Self {
        PairData {
            pc: String::new(),
            hosts: Vec::new(),
            port: DEFAULT_LAN_PORT,
            fingerprint: String::new(),
            key: String::new(),
        }
    }
}

/// `POST /api/pair/claim` body.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PairClaimRequest {
    pub code: String,
    pub device: String,
}

/// `POST /api/pair/claim` response.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PairClaimResponse {
    pub key: String,
    pub name: String,
}

/// Format a hex fingerprint as the `AB-12-CD` check string.
/// Returns an empty string if fewer than 6 hex characters are given.
pub fn check_string(fingerprint_hex: &str) -> String {
    let h: String = fingerprint_hex
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(6)
        .collect::<String>()
        .to_uppercase();
    if h.len() < 6 {
        return String::new();
    }
    format!("{}-{}-{}", &h[0..2], &h[2..4], &h[4..6])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pair_start_round_trip() {
        let p = PairStart {
            enabled: true,
            pc: "DESKTOP-X".into(),
            hosts: vec!["192.168.1.20".into()],
            port: 8766,
            expires_at: 1_760_000_120_000,
            attempt: 1,
            check: "AB-12-CD".into(),
            code: "123456".into(),
            link: "rustbox://pair?pc=x".into(),
            qr: "<svg/>".into(),
        };
        let j = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<PairStart>(&j).unwrap(), p);
        let d: PairStart = serde_json::from_str("{}").unwrap();
        assert_eq!(d.port, 8766);
    }

    #[test]
    fn pair_data_and_claim_round_trip() {
        let d = PairData {
            pc: "p".into(),
            hosts: vec!["h".into()],
            port: 8766,
            fingerprint: "ab".into(),
            key: "k".into(),
        };
        let j = serde_json::to_string(&d).unwrap();
        assert_eq!(serde_json::from_str::<PairData>(&j).unwrap(), d);
        let q = PairClaimRequest {
            code: "123456".into(),
            device: "Pixel 4a".into(),
        };
        let j = serde_json::to_string(&q).unwrap();
        assert_eq!(serde_json::from_str::<PairClaimRequest>(&j).unwrap(), q);
        let r = PairClaimResponse {
            key: "k".into(),
            name: "pc".into(),
        };
        let j = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<PairClaimResponse>(&j).unwrap(), r);
    }

    #[test]
    fn check_format() {
        assert_eq!(check_string("ab12cdef"), "AB-12-CD");
        assert_eq!(check_string("ab1"), "");
    }
}
