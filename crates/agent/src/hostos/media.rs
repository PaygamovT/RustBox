//! Now playing and transport controls: MPRIS through `playerctl` (Linux), AppleScript for Spotify
//! and Music (macOS).

use std::time::Duration;

use anyhow::{bail, Result};

use super::{applescript_str, first_ok, run, Cmd, Os};

/// What a player reports, before it is turned into the agent's `Media`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NowPlaying {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// `playing`, `paused` or `stopped`.
    pub status: &'static str,
    pub pos_ms: Option<i64>,
    pub dur_ms: Option<i64>,
}

const SEP: &str = "\u{1f}";
/// playerctl format: fields separated by U+001F so titles may contain anything else.
const PLAYERCTL_FORMAT: &str = "{{playerName}}\u{1f}{{status}}\u{1f}{{title}}\u{1f}{{artist}}\u{1f}{{album}}\u{1f}{{position}}\u{1f}{{mpris:length}}";

fn status_of(s: &str) -> &'static str {
    match s.trim().to_lowercase().as_str() {
        "playing" => "playing",
        "paused" => "paused",
        _ => "stopped",
    }
}

fn micros_to_ms(s: &str) -> Option<i64> {
    s.trim()
        .parse::<i64>()
        .ok()
        .filter(|v| *v >= 0)
        .map(|v| v / 1000)
}

fn seconds_to_ms(s: &str) -> Option<i64> {
    s.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| *v >= 0.0)
        .map(|v| (v * 1000.0) as i64)
}

fn title_case(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Parses one `playerctl metadata --format` line.
pub fn parse_playerctl(line: &str) -> Option<NowPlaying> {
    let f: Vec<&str> = line.trim_end_matches(['\r', '\n']).split(SEP).collect();
    if f.len() < 7 {
        return None;
    }
    let status = status_of(f[1]);
    // an idle player with no track at all is "nothing playing"
    if f[2].trim().is_empty() && f[3].trim().is_empty() && status == "stopped" {
        return None;
    }
    Some(NowPlaying {
        app: title_case(f[0].split('.').next().unwrap_or(f[0])),
        title: f[2].trim().into(),
        artist: f[3].trim().into(),
        album: f[4].trim().into(),
        status,
        pos_ms: micros_to_ms(f[5]),
        dur_ms: micros_to_ms(f[6]),
    })
}

/// AppleScript that answers one line `app<US>state<US>title<US>artist<US>album<US>pos s<US>dur ms`
/// for the first of Spotify / Music that is running, or an empty string.
pub fn mac_query_script() -> String {
    let one = |app: &str, dur_div: &str| {
        format!(
            "if application {name} is running then\n tell application {name}\n  set st to player state as string\n  if st is not \"stopped\" then\n   set t to current track\n   return {name} & US & st & US & (name of t) & US & (artist of t) & US & (album of t) & US & (player position as string) & US & (((duration of t) {dur_div}) as string)\n  end if\n end tell\nend if\n",
            name = applescript_str(app)
        )
    };
    format!(
        "set US to character id 31\n{}{}return \"\"",
        one("Spotify", "as integer"),
        one("Music", "* 1000 as integer")
    )
}

/// Parses the answer of [`mac_query_script`] (position in seconds, duration in ms).
pub fn parse_mac(out: &str) -> Option<NowPlaying> {
    let f: Vec<&str> = out.trim_end_matches(['\r', '\n']).split(SEP).collect();
    if f.len() < 7 {
        return None;
    }
    Some(NowPlaying {
        app: f[0].into(),
        status: status_of(f[1]),
        title: f[2].trim().into(),
        artist: f[3].trim().into(),
        album: f[4].trim().into(),
        pos_ms: seconds_to_ms(f[5]),
        dur_ms: f[6].trim().parse::<i64>().ok().filter(|v| *v > 0),
    })
}

pub fn query_cmd(os: Os) -> Option<Cmd> {
    match os {
        Os::Linux => Some(Cmd::new(
            "playerctl",
            &["metadata", "--format", PLAYERCTL_FORMAT],
        )),
        Os::Mac => Some(Cmd {
            program: "osascript".into(),
            args: vec!["-e".into(), mac_query_script()],
        }),
        _ => None,
    }
}

/// The transport command for `op` (`play_pause`, `play`, `pause`, `stop`, `next`, `prev`).
pub fn control_cmd(os: Os, op: &str) -> Result<Cmd> {
    match os {
        Os::Linux => {
            let a = match op {
                "play_pause" => "play-pause",
                "play" => "play",
                "pause" => "pause",
                "stop" => "stop",
                "next" => "next",
                "prev" => "previous",
                other => bail!("unknown media operation '{other}'"),
            };
            Ok(Cmd::new("playerctl", &[a]))
        }
        Os::Mac => {
            let verb = match op {
                "play_pause" => "playpause",
                "play" => "play",
                "pause" => "pause",
                "stop" => "pause",
                "next" => "next track",
                "prev" => "previous track",
                other => bail!("unknown media operation '{other}'"),
            };
            let script = format!(
                "if application \"Spotify\" is running then\n tell application \"Spotify\" to {verb}\nelse if application \"Music\" is running then\n tell application \"Music\" to {verb}\nend if"
            );
            Ok(Cmd {
                program: "osascript".into(),
                args: vec!["-e".into(), script],
            })
        }
        _ => bail!("media control is not supported on this system"),
    }
}

pub fn query() -> Result<Option<NowPlaying>> {
    let os = Os::current();
    let Some(cmd) = query_cmd(os) else {
        bail!("media sessions are not supported on this system");
    };
    let out = match run(&cmd, Duration::from_secs(4)) {
        Ok(o) => o,
        // playerctl exits 1 with "No players found" when nothing runs: that is not an error
        Err(e)
            if os == Os::Linux
                && super::has("playerctl")
                && !e.to_string().contains("cannot start") =>
        {
            return Ok(None)
        }
        Err(e) if os == Os::Linux => bail!("install playerctl for media info ({e})"),
        Err(e) => return Err(e),
    };
    Ok(match os {
        Os::Mac => parse_mac(&out),
        _ => parse_playerctl(out.lines().next().unwrap_or("")),
    })
}

pub fn control(op: &str) -> Result<()> {
    let cmd = control_cmd(Os::current(), op)?;
    first_ok(&[cmd], Duration::from_secs(4)).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playerctl_line() {
        let l = "spotify\u{1f}Playing\u{1f}Song | One\u{1f}Band\u{1f}Album\u{1f}65000000\u{1f}201000000\n";
        let n = parse_playerctl(l).unwrap();
        assert_eq!(
            (n.app.as_str(), n.status, n.title.as_str()),
            ("Spotify", "playing", "Song | One")
        );
        assert_eq!((n.pos_ms, n.dur_ms), (Some(65_000), Some(201_000)));
        let idle = "vlc\u{1f}Stopped\u{1f}\u{1f}\u{1f}\u{1f}\u{1f}";
        assert!(parse_playerctl(idle).is_none());
        assert!(parse_playerctl("garbage").is_none());
        let browser = "firefox.instance123\u{1f}Paused\u{1f}Clip\u{1f}\u{1f}\u{1f}\u{1f}";
        assert_eq!(parse_playerctl(browser).unwrap().app, "Firefox");
    }

    #[test]
    fn mac_answer() {
        let n =
            parse_mac("Music\u{1f}playing\u{1f}T\u{1f}A\u{1f}B\u{1f}12,5\u{1f}240000\n").unwrap();
        assert_eq!(
            (n.pos_ms, n.dur_ms, n.status),
            (Some(12_500), Some(240_000), "playing")
        );
        assert!(parse_mac("").is_none());
    }

    #[test]
    fn commands() {
        assert_eq!(
            control_cmd(Os::Linux, "prev").unwrap(),
            Cmd::new("playerctl", &["previous"])
        );
        assert_eq!(
            control_cmd(Os::Linux, "play_pause").unwrap().args,
            ["play-pause"]
        );
        assert!(control_cmd(Os::Linux, "rm -rf").is_err());
        let m = control_cmd(Os::Mac, "next").unwrap();
        assert_eq!(m.program, "osascript");
        assert!(m.args[1].contains("next track"));
        assert!(control_cmd(Os::Windows, "play").is_err());
        assert!(query_cmd(Os::Mac).unwrap().args[1].contains("Spotify"));
        assert!(query_cmd(Os::Windows).is_none());
    }
}
