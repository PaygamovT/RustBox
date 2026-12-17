//! Constants shared by agent and phone.

/// Protocol version (`docs/PROTOCOL.md` v2).
pub const PROTOCOL_VERSION: u32 = 2;
/// Loopback HTTP listener (editor, pairing start).
pub const DEFAULT_LOCAL_PORT: u16 = 8765;
/// LAN HTTPS listener.
pub const DEFAULT_LAN_PORT: u16 = 8766;
/// USB (adb reverse) HTTP listener on the PC.
pub const DEFAULT_USB_PORT: u16 = 8767;
/// Port the phone connects to on its own loopback for the USB tunnel.
pub const DEFAULT_PHONE_PORT: u16 = 8767;
/// Auth header carrying the phone key.
pub const KEY_HEADER: &str = "X-RustBox-Key";
/// SSE keepalive comment interval, seconds.
pub const SSE_KEEPALIVE_SECS: u64 = 15;
/// Stream stall (seconds) after which the phone treats the stream as dropped.
pub const SSE_STALL_SECS: u64 = 5;
/// Pairing code validity, seconds.
pub const PAIR_CODE_TTL_SECS: u64 = 120;
/// Wrong pairing attempts before the code is invalidated.
pub const PAIR_MAX_WRONG_ATTEMPTS: u32 = 5;
