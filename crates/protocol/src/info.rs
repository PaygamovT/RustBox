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
    /// Self-update check (absent when the agent has no release feed configured).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update: Option<UpdateInfo>,
    /// The phone app this agent hands out (absent when it has none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone_app: Option<PhoneApp>,
}

/// Files of the phone app an agent offers (`docs/PROTOCOL.md`, "Phone app updates").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhoneApp {
    /// Android ABI of the library, `arm64-v8a`.
    pub abi: String,
    /// Version of the Java shell and manifest the library needs. A phone with this shell or a
    /// newer one only swaps the library; one with an older shell needs the APK.
    pub shell: u32,
    /// Version of the shell inside the APK. When it is newer than the phone's, some widgets offer
    /// to install it; nothing else asks for it.
    pub apk_shell: u32,
    /// SHA-256 (hex) and size of the program itself, `GET /api/phone-app/lib`.
    pub lib_sha256: String,
    pub lib_size: u64,
    /// The same for the whole package, `GET /api/phone-app/apk`.
    pub apk_sha256: String,
    pub apk_size: u64,
}

/// Result of the agent's release-feed check. The agent never installs anything by itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateInfo {
    /// A newer version than the running one is published.
    pub available: bool,
    /// Newest version in the feed (empty until the first successful check).
    pub latest: String,
    /// Where to read about / download it.
    pub url: String,
    /// Release notes (shortened).
    pub notes: String,
    /// Unix ms of the last successful check (0 = never).
    pub checked_at: u64,
    /// Why the last check failed (empty when it worked).
    pub error: String,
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
            update: None,
            phone_app: None,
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
            update: Some(UpdateInfo {
                available: true,
                latest: "0.2.0".into(),
                ..UpdateInfo::default()
            }),
            phone_app: Some(PhoneApp {
                abi: "arm64-v8a".into(),
                shell: 1,
                ..PhoneApp::default()
            }),
        };
        let s = serde_json::to_string(&i).unwrap();
        assert_eq!(serde_json::from_str::<Info>(&s).unwrap(), i);
        // no feed configured: the key is absent, old clients see the old shape
        assert!(!serde_json::to_string(&Info::default())
            .unwrap()
            .contains("update"));
        let d: Info = serde_json::from_str(r#"{"pc":"a","extra":1}"#).unwrap();
        assert_eq!(d.pc, "a");
        assert_eq!(d.usb_port, 8767);
        assert_eq!(d.lan_port, 8766);
        assert_eq!(d.protocol, 1);
        let v2: Info = serde_json::from_str(r#"{"protocol":2}"#).unwrap();
        assert_eq!(v2.protocol, 2);
    }
}
