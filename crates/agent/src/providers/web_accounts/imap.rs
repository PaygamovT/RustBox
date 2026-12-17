//! Minimal IMAP client: LOGIN and STATUS only. Counts are read, nothing is opened, fetched or marked.

use std::io::{BufRead, BufReader, Read, Write};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};

use super::tls::{self, Stream, Tls};

const MAX_LINE: u64 = 64 * 1024;
const MAX_LINES: usize = 200;

pub struct Imap {
    r: BufReader<Stream>,
    n: u32,
}

/// Quote an IMAP string; `None` when it holds characters that cannot be quoted safely.
pub fn quote(s: &str) -> Option<String> {
    if s.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")))
}

#[derive(Debug, PartialEq, Eq, Default, Clone, Copy)]
pub struct Counts {
    pub messages: u32,
    pub unseen: u32,
}

/// Parse `* STATUS "INBOX" (MESSAGES 12 UNSEEN 3)`.
pub fn parse_status(line: &str) -> Option<Counts> {
    let up = line.to_ascii_uppercase();
    if !up.starts_with("* STATUS ") {
        return None;
    }
    let open = line.rfind('(')?;
    let items: Vec<&str> = line[open + 1..].trim_end_matches(')').split_whitespace().collect();
    let mut c = Counts::default();
    for pair in items.chunks(2) {
        if let [k, v] = pair {
            let v = v.parse().unwrap_or(0);
            match k.to_ascii_uppercase().as_str() {
                "MESSAGES" => c.messages = v,
                "UNSEEN" => c.unseen = v,
                _ => {}
            }
        }
    }
    Some(c)
}

impl Imap {
    pub fn connect(host: &str, port: u16, tls_mode: Tls, timeout: Duration) -> Result<Imap> {
        let s = tls::connect(host, port, tls_mode, timeout)?;
        let mut i = Imap { r: BufReader::new(s), n: 0 };
        let greeting = i.line()?;
        if !greeting.starts_with("* OK") && !greeting.starts_with("* PREAUTH") {
            bail!("not an IMAP server");
        }
        Ok(i)
    }

    fn line(&mut self) -> Result<String> {
        let mut buf = String::new();
        let n = (&mut self.r).take(MAX_LINE).read_line(&mut buf).map_err(|_| anyhow!("connection lost"))?;
        if n == 0 {
            bail!("connection closed");
        }
        Ok(buf.trim_end().to_string())
    }

    /// Send `cmd` and collect the untagged lines up to the tagged answer.
    fn run(&mut self, cmd: &str) -> Result<Vec<String>> {
        self.n += 1;
        let tag = format!("a{}", self.n);
        self.r
            .get_mut()
            .write_all(format!("{tag} {cmd}\r\n").as_bytes())
            .map_err(|_| anyhow!("connection lost"))?;
        let mut lines = Vec::new();
        for _ in 0..MAX_LINES {
            let l = self.line()?;
            if let Some(rest) = l.strip_prefix(&format!("{tag} ")) {
                let status = rest.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
                return if status == "OK" { Ok(lines) } else { Err(anyhow!("{}", status)) };
            }
            lines.push(l);
        }
        bail!("too many lines in the answer")
    }

    pub fn login(&mut self, user: &str, pass: &str) -> Result<()> {
        let (Some(u), Some(p)) = (quote(user), quote(pass)) else {
            bail!("the user name or password has unusable characters");
        };
        self.run(&format!("LOGIN {u} {p}")).map(|_| ()).map_err(|_| anyhow!("login refused"))
    }

    pub fn status(&mut self, folder: &str) -> Result<Counts> {
        let q = quote(folder).ok_or_else(|| anyhow!("bad folder name"))?;
        let lines = self.run(&format!("STATUS {q} (MESSAGES UNSEEN)")).map_err(|_| anyhow!("folder '{folder}' not available"))?;
        lines.iter().find_map(|l| parse_status(l)).ok_or_else(|| anyhow!("no counts for '{folder}'"))
    }

    pub fn logout(mut self) {
        let _ = self.run("LOGOUT");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_line() {
        assert_eq!(parse_status("* STATUS \"INBOX\" (MESSAGES 12 UNSEEN 3)"), Some(Counts { messages: 12, unseen: 3 }));
        assert_eq!(parse_status("* STATUS INBOX (UNSEEN 1 MESSAGES 9)"), Some(Counts { messages: 9, unseen: 1 }));
        assert_eq!(parse_status("* OK hello"), None);
    }

    #[test]
    fn quoting() {
        assert_eq!(quote("a\"b\\c").unwrap(), "\"a\\\"b\\\\c\"");
        assert!(quote("a\r\nb").is_none());
    }
}
