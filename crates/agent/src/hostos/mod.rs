//! Linux and macOS back ends for the features that use Win32/WinRT on Windows.
//!
//! Everything here is plain Rust: command lines are *built* and command output is *parsed* by pure
//! functions that take the operating system as an argument, so the unit tests run on every host
//! (the Windows development PC included). Only [`run`] touches the system: it starts a program
//! with a timeout and no console window. Every public entry point degrades to an `Err` with a
//! readable message when the helper program (`playerctl`, `wpctl`, ...) is not installed.

use std::process::Command;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};

pub mod audio;
pub mod bright;
pub mod media;
pub mod power;

/// The operating system family the agent runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    Linux,
    Mac,
    Other,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else if cfg!(unix) {
            // Linux, the BSDs and Android share the freedesktop tool names.
            Os::Linux
        } else {
            Os::Other
        }
    }
}

/// A program and its arguments (what the builders return and the tests compare).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cmd {
    pub program: String,
    pub args: Vec<String>,
}

impl Cmd {
    pub fn new(program: &str, args: &[&str]) -> Cmd {
        Cmd {
            program: program.into(),
            args: args.iter().map(|s| s.to_string()).collect(),
        }
    }
}

/// Runs `cmd` (at most `timeout`, output capped at 64 KB) and returns its text when it exited 0.
pub fn run(cmd: &Cmd, timeout: Duration) -> Result<String> {
    let mut c = Command::new(&cmd.program);
    c.args(&cmd.args);
    let (text, code) = crate::providers::media_input::exec::run_capture(c, timeout, 64 * 1024)
        .map_err(|e| anyhow!("{}: {e}", cmd.program))?;
    match code {
        Some(0) => Ok(text),
        Some(n) => bail!(
            "{} ended with code {n}: {}",
            cmd.program,
            text.trim().lines().next().unwrap_or("")
        ),
        None => bail!("{} was stopped", cmd.program),
    }
}

/// True when `program` can be started (it exists on `PATH`).
pub fn has(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|d| {
        let p = d.join(program);
        p.is_file() || (cfg!(windows) && d.join(format!("{program}.exe")).is_file())
    })
}

/// Tries each candidate in order and returns the first success; the error names the last failure.
pub fn first_ok(cmds: &[Cmd], timeout: Duration) -> Result<(usize, String)> {
    let mut last = anyhow!("nothing to run");
    for (i, c) in cmds.iter().enumerate() {
        match run(c, timeout) {
            Ok(t) => return Ok((i, t)),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// AppleScript string literal (quotes and backslashes escaped).
pub fn applescript_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_is_known_here() {
        assert_ne!(Os::current(), Os::Other);
    }

    #[test]
    fn applescript_escapes() {
        assert_eq!(applescript_str(r#"a"b\c"#), r#""a\"b\\c""#);
    }

    #[test]
    fn missing_program_is_an_error_not_a_panic() {
        assert!(run(
            &Cmd::new("definitely-not-a-program-xyz", &[]),
            Duration::from_secs(2)
        )
        .is_err());
        assert!(!has("definitely-not-a-program-xyz"));
    }
}
