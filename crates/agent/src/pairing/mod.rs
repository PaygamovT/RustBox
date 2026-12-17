//! One-time pairing codes for Wi-Fi pairing (`docs/PROTOCOL.md` section 4).
//!
//! A code is 6 digits, valid [`PAIR_CODE_TTL_SECS`] seconds, single use, and invalidated after
//! [`PAIR_MAX_WRONG_ATTEMPTS`] wrong guesses. Starting a new session replaces the old one.

use std::fmt::Write as _;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::sync::{Arc, Mutex};

use rustbox_protocol::{check_string, PairStart, PAIR_CODE_TTL_SECS, PAIR_MAX_WRONG_ATTEMPTS};
use subtle::ConstantTimeEq;

use crate::server::Clock;

/// Why a claim was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairError {
    /// No code is active (never started, cancelled, already used, or locked out).
    NoCode,
    /// The code's 120 s validity ran out.
    Expired,
    /// Wrong code; `remaining` attempts are left (0 means the code was just invalidated).
    Wrong { remaining: u32 },
}

struct Session {
    code: String,
    expires_at: u64,
    wrong: u32,
    attempt: u32,
}

#[derive(Default)]
struct Inner {
    session: Option<Session>,
    attempt: u32,
    claims: u64,
}

/// Result of [`PairingManager::start`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    pub code: String,
    pub expires_at: u64,
    pub attempt: u32,
}

pub struct PairingManager {
    clock: Arc<dyn Clock>,
    inner: Mutex<Inner>,
}

impl PairingManager {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        PairingManager {
            clock,
            inner: Mutex::new(Inner::default()),
        }
    }

    /// Create a fresh code, replacing any active one.
    pub fn start(&self) -> Started {
        let code = format!("{:06}", rand::random_range(0..1_000_000u32));
        let expires_at = self.clock.now_ms() + PAIR_CODE_TTL_SECS * 1000;
        let mut g = self.inner.lock().unwrap();
        g.attempt += 1;
        let attempt = g.attempt;
        g.session = Some(Session {
            code: code.clone(),
            expires_at,
            wrong: 0,
            attempt,
        });
        Started {
            code,
            expires_at,
            attempt,
        }
    }

    /// Cancel the session identified by `attempt`. Returns true if it was the active one.
    pub fn cancel(&self, attempt: u32) -> bool {
        let mut g = self.inner.lock().unwrap();
        if g.session.as_ref().is_some_and(|s| s.attempt == attempt) {
            g.session = None;
            true
        } else {
            false
        }
    }

    /// Number of successful claims so far.
    pub fn claims(&self) -> u64 {
        self.inner.lock().unwrap().claims
    }

    /// Check `code`; on success the code is consumed and the claim counter incremented.
    pub fn claim(&self, code: &str) -> Result<(), PairError> {
        let now = self.clock.now_ms();
        let mut g = self.inner.lock().unwrap();
        let Some(s) = g.session.as_mut() else {
            return Err(PairError::NoCode);
        };
        if now >= s.expires_at {
            g.session = None;
            return Err(PairError::Expired);
        }
        let ok: bool = s.code.as_bytes().ct_eq(code.as_bytes()).into();
        if ok {
            g.session = None;
            g.claims += 1;
            return Ok(());
        }
        s.wrong += 1;
        let remaining = PAIR_MAX_WRONG_ATTEMPTS.saturating_sub(s.wrong);
        if remaining == 0 {
            g.session = None;
        }
        Err(PairError::Wrong { remaining })
    }
}

/// Local IPv4 addresses a phone could reach: the primary outbound interface address.
/// (Opening a UDP socket "towards" a public address sends nothing; it only selects a route.)
pub fn lan_hosts() -> Vec<String> {
    let probe = || -> Option<IpAddr> {
        let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        s.connect((Ipv4Addr::new(8, 8, 8, 8), 80)).ok()?;
        s.local_addr().ok().map(|a| a.ip())
    };
    match probe() {
        Some(ip) if !ip.is_loopback() && !ip.is_unspecified() => vec![ip.to_string()],
        _ => Vec::new(),
    }
}

fn pct(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// `rustbox://pair?pc=<name>&fp=<fingerprint>&port=<p>&hosts=<h1,h2>&code=<code>`
pub fn pair_link(pc: &str, fingerprint: &str, port: u16, hosts: &[String], code: &str) -> String {
    format!(
        "rustbox://pair?pc={}&fp={}&port={}&hosts={}&code={}",
        pct(pc),
        fingerprint,
        port,
        hosts.iter().map(|h| pct(h)).collect::<Vec<_>>().join(","),
        code
    )
}

/// SVG markup of a QR code for `data`.
pub fn qr_svg(data: &str) -> String {
    match qrcode::QrCode::new(data.as_bytes()) {
        Ok(q) => q
            .render::<qrcode::render::svg::Color>()
            .min_dimensions(200, 200)
            .quiet_zone(true)
            .build(),
        Err(_) => String::new(),
    }
}

/// Assemble the `PairStart` response for a started session.
pub fn build_pair_start(
    pc: &str,
    fingerprint: &str,
    port: u16,
    hosts: Vec<String>,
    s: &Started,
) -> PairStart {
    let link = pair_link(pc, fingerprint, port, &hosts, &s.code);
    PairStart {
        enabled: true,
        pc: pc.to_string(),
        hosts,
        port,
        expires_at: s.expires_at,
        attempt: s.attempt,
        check: check_string(fingerprint),
        code: s.code.clone(),
        qr: qr_svg(&link),
        link,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::ManualClock;

    fn mgr() -> (Arc<ManualClock>, PairingManager) {
        let c = Arc::new(ManualClock::new(1_000));
        (c.clone(), PairingManager::new(c))
    }

    #[test]
    fn single_use() {
        let (_, m) = mgr();
        assert_eq!(m.claim("000000"), Err(PairError::NoCode));
        let s = m.start();
        assert_eq!(s.code.len(), 6);
        assert_eq!(s.expires_at, 1_000 + 120_000);
        assert_eq!(m.claim(&s.code), Ok(()));
        assert_eq!(m.claim(&s.code), Err(PairError::NoCode));
        assert_eq!(m.claims(), 1);
    }

    #[test]
    fn lockout_after_five_wrong() {
        let (_, m) = mgr();
        let s = m.start();
        let bad = if s.code == "000000" {
            "000001"
        } else {
            "000000"
        };
        for i in 1..=5 {
            assert_eq!(m.claim(bad), Err(PairError::Wrong { remaining: 5 - i }));
        }
        assert_eq!(m.claim(&s.code), Err(PairError::NoCode));
    }

    #[test]
    fn expiry_and_restart_and_cancel() {
        let (c, m) = mgr();
        let s = m.start();
        c.advance_ms(120_000);
        assert_eq!(m.claim(&s.code), Err(PairError::Expired));
        let s1 = m.start();
        let s2 = m.start();
        assert_eq!(s2.attempt, s1.attempt + 1);
        assert!(!m.cancel(s1.attempt));
        assert!(m.cancel(s2.attempt));
        assert_eq!(m.claim(&s2.code), Err(PairError::NoCode));
    }

    #[test]
    fn link_and_qr() {
        let l = pair_link("MY PC", "abcd", 8766, &["10.0.0.2".into()], "123456");
        assert_eq!(
            l,
            "rustbox://pair?pc=MY%20PC&fp=abcd&port=8766&hosts=10.0.0.2&code=123456"
        );
        assert!(qr_svg(&l).contains("<svg"));
    }
}
