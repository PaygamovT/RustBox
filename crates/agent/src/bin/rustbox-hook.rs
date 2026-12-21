//! `rustbox-hook`: the command that coding-agent tools run as a hook. It reads the hook JSON on
//! stdin, hands it to the local RustBox agent and prints what the tool expects on stdout.
//! For permission requests it waits for the phone's Allow/Deny (default: deny after the timeout).
//!
//! ```text
//! rustbox-hook <tool> [--event NAME] [--timeout SECS] [--on-timeout deny|ask] [--data-dir DIR]
//! rustbox-hook snippet <tool> [--exe PATH]     print the config snippet for a tool
//! ```
//! Never writes to any tool's configuration; see `docs/HOOKS.md`. If the agent is not running the
//! helper prints nothing and exits 0, so the tool carries on with its own prompt.
//! Std only on purpose (it starts on every tool call); it shares only `hook_snippets.rs` with the agent.

#[path = "../hook_snippets.rs"]
mod hook_snippets;

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::time::Duration;

fn data_dir(arg: Option<String>) -> PathBuf {
    if let Some(a) = arg.or_else(|| std::env::var("RUSTBOX_DATA_DIR").ok()) {
        return PathBuf::from(a);
    }
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| {
                let h = PathBuf::from(h);
                if cfg!(target_os = "macos") {
                    h.join("Library/Application Support")
                } else {
                    h.join(".config")
                }
            })
        })
        .unwrap_or_else(|| PathBuf::from("."));
    if cfg!(any(windows, target_os = "macos")) {
        base.join("RustBox")
    } else {
        base.join("rustbox")
    }
}

fn field(json: &str, key: &str) -> Option<String> {
    let k = format!("\"{key}\"");
    let i = json.find(&k)? + k.len();
    let rest = json[i..].trim_start().strip_prefix(':')?.trim_start();
    if let Some(s) = rest.strip_prefix('"') {
        let mut out = String::new();
        let mut it = s.chars();
        while let Some(c) = it.next() {
            match c {
                '"' => return Some(out),
                '\\' => out.push(it.next()?),
                c => out.push(c),
            }
        }
        None
    } else {
        Some(rest.split([',', '}']).next()?.trim().to_string())
    }
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn post(
    port: u16,
    token: &str,
    tool: &str,
    query: &str,
    body: &str,
    timeout: Duration,
) -> Result<String, String> {
    let addr = ("127.0.0.1", port)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .next()
        .ok_or("no address")?;
    let mut s =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(timeout)).ok();
    s.set_write_timeout(Some(Duration::from_secs(5))).ok();
    let req = format!(
        "POST /api/hook/{tool}?{query} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-RustBox-Hook-Token: {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut resp = String::new();
    s.read_to_string(&mut resp).map_err(|e| e.to_string())?;
    let (head, body) = resp.split_once("\r\n\r\n").ok_or("bad answer")?;
    if !head.starts_with("HTTP/1.1 200") {
        return Err(format!(
            "agent answered: {}",
            head.lines().next().unwrap_or("")
        ));
    }
    // the agent sends `Content-Length` bodies (no chunking) for this route
    Ok(body.to_string())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("snippet") {
        let tool = args.get(1).map(String::as_str).unwrap_or("claude");
        let exe = args
            .iter()
            .position(|a| a == "--exe")
            .and_then(|i| args.get(i + 1).cloned())
            .unwrap_or_else(|| {
                std::env::current_exe()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| "rustbox-hook".into())
            });
        println!("{}", hook_snippets::snippet(tool, &exe));
        return;
    }
    let tool = {
        let mut it = args.iter().enumerate();
        let mut found = None;
        while let Some((i, a)) = it.next() {
            if [
                "--event",
                "--timeout",
                "--on-timeout",
                "--data-dir",
                "--exe",
            ]
            .contains(&a.as_str())
            {
                it.next();
            } else if !a.starts_with('-') && !a.starts_with('{') && found.is_none() {
                found = Some(a.clone());
                let _ = i;
            }
        }
        found
    };
    let Some(tool) = tool else {
        eprintln!("usage: rustbox-hook <tool> [--event NAME] [--timeout SECS] [--on-timeout deny|ask] [--data-dir DIR]");
        std::process::exit(64);
    };
    let opt = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1).cloned())
    };
    let timeout: u64 = opt("--timeout")
        .and_then(|t| t.parse().ok())
        .unwrap_or(120)
        .clamp(5, 300);
    let dir = data_dir(opt("--data-dir"));
    let mut input = String::new();
    let _ = std::io::stdin().take(64 * 1024).read_to_string(&mut input);
    if input.trim().is_empty() {
        // Codex's `notify` passes the JSON as the last argument instead of stdin
        if let Some(j) = args.last().filter(|a| a.trim_start().starts_with('{')) {
            input = j.clone();
        }
    }
    let Ok(info) = std::fs::read_to_string(dir.join("hook.json")) else {
        return;
    };
    let (Some(port), Some(token)) = (
        field(&info, "port").and_then(|p| p.parse::<u16>().ok()),
        field(&info, "token"),
    ) else {
        return;
    };
    let mut q = format!("timeout={timeout}");
    if let Some(e) = opt("--event") {
        q.push_str(&format!("&event={}", encode(&e)));
    }
    if let Some(o) = opt("--on-timeout") {
        q.push_str(&format!("&on_timeout={}", encode(&o)));
    }
    match post(
        port,
        &token,
        &tool,
        &q,
        &input,
        Duration::from_secs(timeout + 10),
    ) {
        Ok(body) => {
            let stdout = field_json_string(&body, "stdout");
            let stderr = field_json_string(&body, "stderr");
            let exit: i32 = field(&body, "exit")
                .and_then(|e| e.parse().ok())
                .unwrap_or(0);
            if !stdout.is_empty() {
                println!("{stdout}");
            }
            if !stderr.is_empty() {
                eprintln!("{stderr}");
            }
            std::process::exit(exit);
        }
        Err(_) => {} // agent not running / not reachable: stay out of the tool's way
    }
}

/// A JSON string field with the standard escapes decoded (`\n`, `\"`, `\\`, `\uXXXX`).
fn field_json_string(json: &str, key: &str) -> String {
    let k = format!("\"{key}\"");
    let Some(i) = json.find(&k) else {
        return String::new();
    };
    let Some(rest) = json[i + k.len()..]
        .trim_start()
        .strip_prefix(':')
        .map(str::trim_start)
    else {
        return String::new();
    };
    let Some(s) = rest.strip_prefix('"') else {
        return String::new();
    };
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => break,
            '\\' => match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => {}
                Some('u') => {
                    let hex: String = it.by_ref().take(4).collect();
                    out.push(
                        u32::from_str_radix(&hex, 16)
                            .ok()
                            .and_then(char::from_u32)
                            .unwrap_or('?'),
                    );
                }
                Some(o) => out.push(o),
                None => break,
            },
            c => out.push(c),
        }
    }
    out
}
