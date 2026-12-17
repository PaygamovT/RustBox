//! Parsing of adb text output.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceState {
    Device,
    Unauthorized,
    Offline,
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    pub state: DeviceState,
    pub model: Option<String>,
    pub is_wifi: bool,
}

/// Parses the output of `adb devices -l`.
pub fn parse_devices(text: &str) -> Vec<Device> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty()
            || line.starts_with("List of devices")
            || line.starts_with('*')
            || line.starts_with("adb server")
        {
            continue;
        }
        let mut it = line.split_whitespace();
        let (Some(serial), Some(state)) = (it.next(), it.next()) else {
            continue;
        };
        let model = it
            .filter_map(|t| t.strip_prefix("model:"))
            .next()
            .map(|m| m.replace('_', " "))
            .filter(|m| !m.is_empty());
        let state = match state {
            "device" => DeviceState::Device,
            "unauthorized" => DeviceState::Unauthorized,
            "offline" => DeviceState::Offline,
            other => DeviceState::Other(other.to_string()),
        };
        let is_wifi = serial.contains(':') || serial.contains("_adb-tls-connect");
        out.push(Device {
            serial: serial.to_string(),
            state,
            model,
            is_wifi,
        });
    }
    out
}

/// Parses `adb reverse --list` into `(remote, local)` pairs, e.g. `("tcp:8767", "tcp:8767")`.
/// Handles both `host-19 tcp:A tcp:B` and `tcp:A tcp:B` line shapes.
pub fn parse_reverse_list(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let toks: Vec<&str> = l.split_whitespace().collect();
            if toks.len() >= 2 {
                Some((
                    toks[toks.len() - 2].to_string(),
                    toks[toks.len() - 1].to_string(),
                ))
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typical_listing() {
        let t = "List of devices attached\n\
R5CT123ABC             device usb:1-2 product:b2qxeea model:SM_F711B device:b2q transport_id:3\n\
192.168.1.20:5555      device product:x model:Pixel_7 device:y transport_id:4\n\
ZZZ                    unauthorized usb:1-3 transport_id:5\n\
OFF1                   offline\n\
REC1                   recovery\n\n";
        let d = parse_devices(t);
        assert_eq!(d.len(), 5);
        assert_eq!(d[0].serial, "R5CT123ABC");
        assert_eq!(d[0].state, DeviceState::Device);
        assert_eq!(d[0].model.as_deref(), Some("SM F711B"));
        assert!(!d[0].is_wifi);
        assert!(d[1].is_wifi);
        assert_eq!(d[2].state, DeviceState::Unauthorized);
        assert_eq!(d[2].model, None);
        assert_eq!(d[3].state, DeviceState::Offline);
        assert_eq!(d[4].state, DeviceState::Other("recovery".into()));
    }

    #[test]
    fn daemon_noise_and_empty() {
        let t = "* daemon not running; starting now at tcp:5037\n* daemon started successfully\nList of devices attached\n\n";
        assert!(parse_devices(t).is_empty());
        assert!(parse_devices("").is_empty());
        assert!(parse_devices("garbage").is_empty());
    }

    #[test]
    fn crlf_and_mdns() {
        let t = "List of devices attached\r\nadb-ABC123-xyz._adb-tls-connect._tcp device product:a model:P\r\n";
        let d = parse_devices(t);
        assert_eq!(d.len(), 1);
        assert!(d[0].is_wifi);
        assert_eq!(d[0].model.as_deref(), Some("P"));
    }

    #[test]
    fn reverse_list_shapes() {
        let t = "host-19 tcp:8767 tcp:8767\ntcp:9000 tcp:1234\n\nnoise\n";
        let r = parse_reverse_list(t);
        assert_eq!(
            r,
            vec![
                ("tcp:8767".to_string(), "tcp:8767".to_string()),
                ("tcp:9000".to_string(), "tcp:1234".to_string())
            ]
        );
    }
}
