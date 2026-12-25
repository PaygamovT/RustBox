//! Shortcut specs (`keys:`, `run:`, `ps:`, `open:`) and bounded command execution.
//!
//! Only text taken from the widget options of the *current config* is ever executed; actions
//! carry an index, never command text.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};

use super::keys::Combo;

/// One entry of a shortcut list (`label | action | icon`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    pub spec: String,
    pub icon: String,
}

/// Parse the lines of a `items` option; blank lines and lines without an action are skipped.
pub fn parse_items(lines: &[String]) -> Vec<Item> {
    lines
        .iter()
        .filter_map(|l| {
            let mut it = l.splitn(3, '|').map(str::trim);
            let label = it.next()?.to_string();
            let spec = it.next()?.to_string();
            if spec.is_empty() {
                return None;
            }
            Some(Item {
                label,
                spec,
                icon: it.next().unwrap_or("").to_string(),
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spec {
    Keys(Combo),
    Run { program: String, args: Vec<String> },
    Ps(String),
    Open(String),
}

/// Split a command line on spaces, honouring double quotes (no escapes, no shell).
pub fn split_args(s: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut has = false;
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                has = true;
            }
            c if c.is_whitespace() && !quoted => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => {
                cur.push(c);
                has = true;
            }
        }
    }
    if quoted {
        bail!("unbalanced quote");
    }
    if has {
        out.push(cur);
    }
    Ok(out)
}

pub fn parse_spec(s: &str) -> Result<Spec> {
    let s = s.trim();
    let (kind, rest) = s
        .split_once(':')
        .ok_or_else(|| anyhow!("action must start with keys:, run:, ps: or open:"))?;
    let rest = rest.trim();
    if rest.is_empty() {
        bail!("empty action");
    }
    match kind.trim().to_ascii_lowercase().as_str() {
        "keys" => Ok(Spec::Keys(Combo::parse(rest)?)),
        "run" => {
            let mut parts = split_args(rest)?;
            if parts.is_empty() {
                bail!("empty program");
            }
            let program = parts.remove(0);
            Ok(Spec::Run { program, args: parts })
        }
        "ps" => Ok(Spec::Ps(rest.to_string())),
        "open" => {
            let ok = rest.starts_with("http://")
                || rest.starts_with("https://")
                || std::path::Path::new(rest).exists();
            if !ok {
                bail!("open: needs an http(s) URL or an existing path");
            }
            Ok(Spec::Open(rest.to_string()))
        }
        other => bail!("unknown action kind '{other}'"),
    }
}

#[cfg(windows)]
fn quiet(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}
#[cfg(not(windows))]
fn quiet(_: &mut Command) {}

/// Windows PowerShell answers in the system's old code page, which turns every letter it lacks into
/// `?`. Ask for UTF-8 first.
pub fn utf8_script(script: &str) -> String {
    format!("try {{ [Console]::OutputEncoding = New-Object Text.UTF8Encoding $false }} catch {{}}; {script}")
}

fn shell_command(script: &str) -> Command {
    if cfg!(windows) {
        let mut c = Command::new("powershell.exe");
        c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command"]).arg(utf8_script(script));
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", script]);
        c
    }
}

/// Run `cmd`, wait at most `timeout` (then kill it) and return the combined, size-limited output.
pub fn run_capture(mut cmd: Command, timeout: Duration, max_bytes: usize) -> Result<(String, Option<i32>)> {
    quiet(&mut cmd);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().context("cannot start the command")?;
    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    let limit = max_bytes as u64;
    let h_out = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(o) = out.as_mut() {
            let _ = o.take(limit).read_to_end(&mut b);
        }
        b
    });
    let h_err = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(o) = err.as_mut() {
            let _ = o.take(limit).read_to_end(&mut b);
        }
        b
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break Some(s);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut text = String::from_utf8_lossy(&h_out.join().unwrap_or_default()).into_owned();
    let e = String::from_utf8_lossy(&h_err.join().unwrap_or_default()).into_owned();
    if !e.trim().is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&e);
    }
    match status {
        Some(s) => Ok((text, s.code())),
        None => bail!("timed out after {} s", timeout.as_secs()),
    }
}

/// Output of a user command (the `command` widget): PowerShell on Windows, `sh` elsewhere.
pub fn run_shell_text(script: &str, timeout: Duration) -> Result<String> {
    let (text, _code) = run_capture(shell_command(script), timeout, 8192)?;
    Ok(text.trim_end().to_string())
}

/// Start a program without waiting for it.
fn launch(mut cmd: Command) -> Result<()> {
    quiet(&mut cmd);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = cmd.spawn().context("cannot start the program")?;
    // reap it in the background so it never lingers as a zombie
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Execute a parsed shortcut. `keys:` and `open:` finish at once, `ps:` is bounded to 8 s.
pub fn execute(spec: &Spec) -> Result<()> {
    match spec {
        Spec::Keys(c) => {
            if !super::keys::KEY_LIMIT.allow() {
                bail!("too many key presses, slow down");
            }
            super::keys::press(c)
        }
        Spec::Run { program, args } => {
            let mut c = Command::new(program);
            c.args(args);
            launch(c)
        }
        Spec::Ps(script) => {
            let (_, code) = run_capture(shell_command(script), Duration::from_secs(8), 4096)?;
            match code {
                Some(0) | None => Ok(()),
                Some(n) => bail!("the command ended with code {n}"),
            }
        }
        Spec::Open(target) => {
            let mut c;
            if cfg!(windows) {
                c = Command::new("explorer.exe");
                c.arg(target);
            } else if cfg!(target_os = "macos") {
                c = Command::new("open");
                c.arg(target);
            } else {
                c = Command::new("xdg-open");
                c.arg(target);
            }
            launch(c)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_and_specs() {
        let items = parse_items(&[
            "Mute | keys:ctrl+shift+m | 🎙".into(),
            "".into(),
            "no action".into(),
            "Calc | run:calc.exe".into(),
        ]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].icon, "🎙");
        assert_eq!(items[1].icon, "");
        assert!(matches!(parse_spec(&items[0].spec), Ok(Spec::Keys(_))));
        assert_eq!(
            parse_spec(&items[1].spec).unwrap(),
            Spec::Run { program: "calc.exe".into(), args: vec![] }
        );
    }

    #[test]
    fn quoting_and_rejections() {
        assert_eq!(split_args(r#"a "b c" d"#).unwrap(), ["a", "b c", "d"]);
        assert!(split_args(r#"a "b"#).is_err());
        for bad in ["keys:", "run:", "nope", "x:y", "open:C:/definitely/not/here/zzz", "open:ftp://h"] {
            assert!(parse_spec(bad).is_err(), "{bad}");
        }
        assert!(matches!(parse_spec("open:https://example.com"), Ok(Spec::Open(_))));
    }

    #[test]
    fn capture_times_out_and_limits() {
        let (t, code) = run_capture(shell_command("echo hi"), Duration::from_secs(20), 100).unwrap();
        assert!(t.contains("hi") && code == Some(0));
    }
}
