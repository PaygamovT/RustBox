//! rustbox-agent
//!
//! Several Windows-only helpers have parsers that stay compiled (and unit-tested) everywhere; on other
//! systems nothing calls them, so dead-code warnings are expected there and silenced.
#![cfg_attr(not(windows), allow(dead_code))]
pub mod adb;
pub mod hook_snippets;
pub mod hostos;
pub mod mcp;
pub mod pairing;
pub mod picture;
pub mod platform;
pub mod providers;
pub mod server;
pub mod stats;
pub mod store;
pub mod tls;
pub mod tray;
pub mod update;
pub mod voice;
