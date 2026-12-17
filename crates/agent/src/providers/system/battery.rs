//! Battery levels (feed `sys-battery`): `{ "devices": [ {name, kind, level, charging} ] }`.
//!
//! Implemented sources: the computer's own battery (Windows `GetSystemPowerStatus`) and Linux
//! `/sys/class/power_supply` (laptop battery and peripherals that report through UPower/HID:
//! `scope=Device`). The vendor HID protocols of the original (Logitech, Razer, Corsair, Sonix) and
//! Bluetooth GATT battery levels are NOT implemented; the data model has room for them (`kind`).

use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub name: String,
    /// `laptop`, `mouse`, `keyboard`, `headset`, `controller`, `phone`, `other`.
    pub kind: &'static str,
    pub level: u8,
    pub charging: bool,
}

pub fn to_json(devices: &[Device]) -> Value {
    json!({
        "devices": devices.iter().map(|d| json!({
            "name": d.name, "kind": d.kind, "level": d.level, "charging": d.charging
        })).collect::<Vec<_>>()
    })
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
/// Guesses the icon kind from a device name.
pub fn kind_of(name: &str) -> &'static str {
    let l = name.to_lowercase();
    if l.contains("mouse") || l.contains("mx master") || l.contains("trackball") {
        "mouse"
    } else if l.contains("keyboard") || l.contains("keys") {
        "keyboard"
    } else if l.contains("head") || l.contains("buds") || l.contains("airpods") || l.contains("earbud") {
        "headset"
    } else if l.contains("controller") || l.contains("gamepad") || l.contains("joy") {
        "controller"
    } else {
        "other"
    }
}

/// The computer's own battery, if it has one.
pub fn system_battery() -> Option<Device> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut s = SYSTEM_POWER_STATUS::default();
        unsafe { GetSystemPowerStatus(&mut s).ok()? };
        // BatteryFlag 128 = no system battery, 255 = unknown; percentage 255 = unknown.
        if s.BatteryFlag & 128 != 0 || s.BatteryLifePercent > 100 {
            return None;
        }
        Some(Device {
            name: "This computer".into(),
            kind: "laptop",
            level: s.BatteryLifePercent,
            charging: s.BatteryFlag & 8 != 0 || (s.ACLineStatus == 1 && s.BatteryLifePercent < 100),
        })
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
/// Parses one `/sys/class/power_supply/<x>` directory given its files.
pub fn parse_power_supply(get: impl Fn(&str) -> Option<String>) -> Option<Device> {
    if get("type")?.trim() != "Battery" {
        return None;
    }
    let level: u8 = get("capacity")?.trim().parse().ok()?;
    let device_scope = get("scope").is_some_and(|s| s.trim() == "Device");
    let status = get("status").unwrap_or_default();
    let name = get("model_name")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| if device_scope { "Device".into() } else { "This computer".into() });
    Some(Device {
        kind: if device_scope { kind_of(&name) } else { "laptop" },
        name,
        level: level.min(100),
        charging: status.trim() == "Charging",
    })
}

#[cfg(target_os = "linux")]
fn linux_devices() -> Vec<Device> {
    let Ok(rd) = std::fs::read_dir("/sys/class/power_supply") else {
        return Vec::new();
    };
    rd.flatten()
        .filter_map(|e| {
            let dir = e.path();
            parse_power_supply(|f| std::fs::read_to_string(dir.join(f)).ok())
        })
        .collect()
}

pub fn sample() -> Value {
    let mut v: Vec<Device> = Vec::new();
    #[cfg(target_os = "linux")]
    v.extend(linux_devices());
    if let Some(b) = system_battery() {
        v.push(b);
    }
    to_json(&v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sysfs_parsing() {
        let files = |kind: &'static str, scope: Option<&'static str>, name: Option<&'static str>| {
            move |f: &str| -> Option<String> {
                match f {
                    "type" => Some(kind.into()),
                    "capacity" => Some("42\n".into()),
                    "status" => Some("Charging\n".into()),
                    "scope" => scope.map(str::to_string),
                    "model_name" => name.map(str::to_string),
                    _ => None,
                }
            }
        };
        let laptop = parse_power_supply(files("Battery", None, None)).unwrap();
        assert_eq!((laptop.kind, laptop.level, laptop.charging), ("laptop", 42, true));
        let mouse = parse_power_supply(files("Battery", Some("Device"), Some("Logitech MX Master 3\n"))).unwrap();
        assert_eq!((mouse.kind, mouse.name.as_str()), ("mouse", "Logitech MX Master 3"));
        assert!(parse_power_supply(files("Mains", None, None)).is_none());
    }

    #[test]
    fn json_shape() {
        let j = to_json(&[Device { name: "A".into(), kind: "headset", level: 7, charging: false }]);
        assert_eq!(j["devices"][0]["level"], 7);
        assert_eq!(kind_of("Razer Basilisk Mouse"), "mouse");
        assert_eq!(kind_of("Xbox Controller"), "controller");
        assert_eq!(kind_of("Whatever"), "other");
    }
}
