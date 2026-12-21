//! Master volume and mute: `wpctl` (PipeWire) or `pactl` (PulseAudio) on Linux, AppleScript on macOS.

use std::time::Duration;

use anyhow::{anyhow, bail, Result};

use super::{first_ok, run, Cmd, Os};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Volume {
    pub level: u8,
    pub muted: bool,
}

const T: Duration = Duration::from_secs(3);

/// `Volume: 0.45 [MUTED]` (wpctl).
pub fn parse_wpctl(out: &str) -> Option<Volume> {
    let rest = out.trim().strip_prefix("Volume:")?;
    let num: f32 = rest.split_whitespace().next()?.parse().ok()?;
    Some(Volume {
        level: (num * 100.0).round().clamp(0.0, 100.0) as u8,
        muted: rest.contains("[MUTED]"),
    })
}

/// First `NN%` of `pactl get-sink-volume` output.
pub fn parse_pactl_volume(out: &str) -> Option<u8> {
    let i = out.find('%')?;
    let digits: String = out[..i]
        .chars()
        .rev()
        .take_while(char::is_ascii_digit)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    digits.parse::<u32>().ok().map(|v| v.min(100) as u8)
}

/// `Mute: yes` of `pactl get-sink-mute`.
pub fn parse_pactl_mute(out: &str) -> Option<bool> {
    Some(
        out.trim()
            .strip_prefix("Mute:")?
            .trim()
            .eq_ignore_ascii_case("yes"),
    )
}

/// `output volume:75, input volume:..., output muted:false` (macOS `get volume settings`).
pub fn parse_mac(out: &str) -> Option<Volume> {
    let field = |k: &str| {
        out.split(',')
            .find_map(|p| p.trim().strip_prefix(k).map(|v| v.trim().to_string()))
    };
    let level = field("output volume:")?.parse::<u32>().ok()?.min(100) as u8;
    let muted = field("output muted:").is_some_and(|v| v == "true");
    Some(Volume { level, muted })
}

pub fn set_level_cmds(os: Os, level: u8) -> Vec<Cmd> {
    let l = level.min(100);
    match os {
        Os::Linux => vec![
            Cmd {
                program: "wpctl".into(),
                args: vec![
                    "set-volume".into(),
                    "@DEFAULT_AUDIO_SINK@".into(),
                    format!("{l}%"),
                ],
            },
            Cmd {
                program: "pactl".into(),
                args: vec![
                    "set-sink-volume".into(),
                    "@DEFAULT_SINK@".into(),
                    format!("{l}%"),
                ],
            },
        ],
        Os::Mac => vec![Cmd {
            program: "osascript".into(),
            args: vec!["-e".into(), format!("set volume output volume {l}")],
        }],
        _ => Vec::new(),
    }
}

pub fn set_mute_cmds(os: Os, muted: bool) -> Vec<Cmd> {
    let n = if muted { "1" } else { "0" };
    match os {
        Os::Linux => vec![
            Cmd::new("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", n]),
            Cmd::new("pactl", &["set-sink-mute", "@DEFAULT_SINK@", n]),
        ],
        Os::Mac => vec![Cmd {
            program: "osascript".into(),
            args: vec!["-e".into(), format!("set volume output muted {muted}")],
        }],
        _ => Vec::new(),
    }
}

pub fn volume() -> Result<Volume> {
    match Os::current() {
        Os::Linux => {
            if let Ok(out) = run(
                &Cmd::new("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]),
                T,
            ) {
                if let Some(v) = parse_wpctl(&out) {
                    return Ok(v);
                }
            }
            let level = run(
                &Cmd::new("pactl", &["get-sink-volume", "@DEFAULT_SINK@"]),
                T,
            )
            .map_err(|_| {
                anyhow!("install wpctl (PipeWire) or pactl (PulseAudio) for volume control")
            })?;
            let mute = run(&Cmd::new("pactl", &["get-sink-mute", "@DEFAULT_SINK@"]), T)?;
            Ok(Volume {
                level: parse_pactl_volume(&level)
                    .ok_or_else(|| anyhow!("unreadable pactl volume"))?,
                muted: parse_pactl_mute(&mute).unwrap_or(false),
            })
        }
        Os::Mac => {
            let out = run(
                &Cmd {
                    program: "osascript".into(),
                    args: vec!["-e".into(), "get volume settings".into()],
                },
                T,
            )?;
            parse_mac(&out).ok_or_else(|| anyhow!("unreadable volume settings"))
        }
        _ => bail!("volume control is not supported on this system"),
    }
}

pub fn set_level(level: u8) -> Result<()> {
    let cmds = set_level_cmds(Os::current(), level);
    if cmds.is_empty() {
        bail!("volume control is not supported on this system");
    }
    first_ok(&cmds, T).map(|_| ())
}

pub fn set_mute(muted: bool) -> Result<()> {
    let cmds = set_mute_cmds(Os::current(), muted);
    if cmds.is_empty() {
        bail!("volume control is not supported on this system");
    }
    first_ok(&cmds, T).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wpctl() {
        assert_eq!(
            parse_wpctl("Volume: 0.45\n"),
            Some(Volume {
                level: 45,
                muted: false
            })
        );
        assert_eq!(
            parse_wpctl("Volume: 1.00 [MUTED]"),
            Some(Volume {
                level: 100,
                muted: true
            })
        );
        assert_eq!(parse_wpctl("Volume: 1.50").unwrap().level, 100);
        assert!(parse_wpctl("nope").is_none());
    }

    #[test]
    fn pactl() {
        let o = "Volume: front-left: 29491 /  45% / -20.80 dB,   front-right: 29491 /  45% / -20.80 dB\n        balance 0.00";
        assert_eq!(parse_pactl_volume(o), Some(45));
        assert_eq!(parse_pactl_mute("Mute: yes\n"), Some(true));
        assert_eq!(parse_pactl_mute("Mute: no"), Some(false));
        assert_eq!(parse_pactl_volume("none"), None);
    }

    #[test]
    fn mac() {
        let v =
            parse_mac("output volume:62, input volume:75, alert volume:100, output muted:true\n")
                .unwrap();
        assert_eq!(
            v,
            Volume {
                level: 62,
                muted: true
            }
        );
        assert!(parse_mac("missing value").is_none());
    }

    #[test]
    fn builders_clamp() {
        assert_eq!(set_level_cmds(Os::Linux, 250)[0].args[2], "100%");
        assert_eq!(
            set_level_cmds(Os::Mac, 30)[0].args[1],
            "set volume output volume 30"
        );
        assert!(set_level_cmds(Os::Windows, 30).is_empty());
        assert_eq!(
            set_mute_cmds(Os::Linux, true)[1].args,
            ["set-sink-mute", "@DEFAULT_SINK@", "1"]
        );
        assert_eq!(
            set_mute_cmds(Os::Mac, false)[0].args[1],
            "set volume output muted false"
        );
    }
}
