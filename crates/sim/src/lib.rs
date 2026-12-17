//! rustbox-sim: a headless RustBox phone, written independently of the real phone app so the
//! protocol contract (`docs/PROTOCOL.md`) is cross-checked from the client side.
//!
//! * [`SimPhone`] talks plain HTTP (USB mode) or HTTPS pinned to a SHA-256 certificate fingerprint
//!   (Wi-Fi mode), pairs, fetches state/config and follows the SSE stream with the reconnect rules
//!   from section 3 (stall detection, 1/2/4/max 10 s backoff, 2 s polling fallback).
//! * Everything received is recorded ([`Record`]) and the connection state is observable
//!   ([`ConnState`]).

mod http;
mod phone;
mod tls;

use std::net::SocketAddr;
use std::time::Duration;

pub use http::HttpResponse;
pub use phone::{EventStream, Record, Recorded, SimPhone};
pub use tls::{cert_fingerprint, normalize_fingerprint};

/// Where and how the phone reaches the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Plain HTTP (USB tunnel or the Local listener).
    Plain(SocketAddr),
    /// HTTPS (LAN listener), certificate pinned by SHA-256 fingerprint (hex, any case/separators).
    Pinned {
        addr: SocketAddr,
        fingerprint: String,
    },
}

impl Target {
    pub fn addr(&self) -> SocketAddr {
        match self {
            Target::Plain(a) => *a,
            Target::Pinned { addr, .. } => *addr,
        }
    }
}

/// Connection state of the stream supervisor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnState {
    /// No stream attempt has succeeded yet.
    Connecting,
    /// Streaming over plain HTTP (USB).
    Usb,
    /// Streaming over pinned HTTPS (Wi-Fi).
    Wifi,
    /// Stream dropped; polling `/api/state` and retrying with backoff.
    Offline,
}

/// Timing knobs. Defaults are the contract values; tests use [`SimConfig::scaled`].
#[derive(Debug, Clone)]
pub struct SimConfig {
    /// No bytes (not even a keepalive) for this long means the stream dropped. Contract: 5 s.
    pub stall: Duration,
    /// First reconnect delay; doubles each failed attempt. Contract: 1 s.
    pub backoff_base: Duration,
    /// Backoff ceiling. Contract: 10 s.
    pub backoff_max: Duration,
    /// Polling interval while the stream is down. Contract: 2 s.
    pub poll_interval: Duration,
    /// Connect / single-request timeout.
    pub io_timeout: Duration,
}

impl Default for SimConfig {
    fn default() -> Self {
        SimConfig {
            stall: Duration::from_secs(5),
            backoff_base: Duration::from_secs(1),
            backoff_max: Duration::from_secs(10),
            poll_interval: Duration::from_secs(2),
            io_timeout: Duration::from_secs(5),
        }
    }
}

impl SimConfig {
    /// Contract timings multiplied by `factor` (e.g. 0.4 gives a 2 s stall, 0.4 s first backoff).
    /// `io_timeout` is left alone.
    pub fn scaled(factor: f64) -> Self {
        let d = SimConfig::default();
        SimConfig {
            stall: d.stall.mul_f64(factor),
            backoff_base: d.backoff_base.mul_f64(factor),
            backoff_max: d.backoff_max.mul_f64(factor),
            poll_interval: d.poll_interval.mul_f64(factor),
            io_timeout: d.io_timeout,
        }
    }

    /// Reconnect delay before attempt number `attempt` (0-based): base, 2x, 4x ... capped at max.
    pub fn backoff(&self, attempt: u32) -> Duration {
        let f = 2u32.saturating_pow(attempt.min(16));
        self.backoff_base.saturating_mul(f).min(self.backoff_max)
    }
}

/// Everything that can go wrong in the simulator.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("tls: {0}")]
    Tls(String),
    #[error("timeout: {0}")]
    Timeout(&'static str),
    #[error("protocol: {0}")]
    Protocol(String),
    #[error("http {status}: {message}")]
    Status { status: u16, message: String },
    #[error("no key set")]
    NoKey,
}

impl From<rustls::Error> for Error {
    fn from(e: rustls::Error) -> Self {
        Error::Tls(e.to_string())
    }
}
