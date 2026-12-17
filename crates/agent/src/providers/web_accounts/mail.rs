//! `mail`: unread counts per IMAP account and folder (STATUS only, nothing is opened or marked).
//!
//! Option `accounts`: one account per line, `name|host[:port]|user|secret|folders|tls`
//! (`folders` comma separated, default INBOX; `tls` `1` default, `0` only for loopback hosts).
//! `secret` names the stored app password.

use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use super::imap::Imap;
use super::net::{is_loopback_host, require_secret};
use super::text_lines;
use super::tls::Tls;
use crate::platform::{Provider, ProviderCtx, Registry};

const MAX_ACCOUNTS: usize = 6;
const MAX_FOLDERS: usize = 6;

#[derive(Debug, PartialEq)]
pub struct Account {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub secret: String,
    pub folders: Vec<String>,
    pub tls: bool,
}

pub fn parse_accounts(text: &str) -> Vec<Result<Account, String>> {
    text_lines(text)
        .into_iter()
        .take(MAX_ACCOUNTS)
        .map(|l| {
            let f: Vec<&str> = l.split('|').map(str::trim).collect();
            if f.len() < 4 || f[0].is_empty() || f[1].is_empty() || f[2].is_empty() || f[3].is_empty() {
                return Err(format!("bad account line (need name|host|user|secret): {}", f.first().copied().unwrap_or("")));
            }
            let (host, port) = match f[1].rsplit_once(':') {
                Some((h, p)) => (h.to_string(), p.parse().map_err(|_| format!("{}: bad port", f[0]))?),
                None => (f[1].to_string(), 993),
            };
            let folders: Vec<String> = f
                .get(4)
                .filter(|s| !s.is_empty())
                .map_or_else(|| vec!["INBOX".to_string()], |s| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).take(MAX_FOLDERS).collect());
            let tls = f.get(5).is_none_or(|s| *s != "0");
            Ok(Account { name: f[0].to_string(), host, port, user: f[2].to_string(), secret: f[3].to_string(), folders, tls })
        })
        .collect()
}

struct Mail;

fn read_account(ctx: &ProviderCtx, a: &Account) -> Result<Value> {
    if !a.tls && !is_loopback_host(&a.host) {
        bail!("plain IMAP is only allowed for localhost; use TLS");
    }
    let pass = require_secret(&ctx.secrets, &a.secret)?;
    let mode = if a.tls { Tls::Verify } else { Tls::None };
    let mut c = Imap::connect(&a.host, a.port, mode, Duration::from_secs(6))?;
    c.login(&a.user, &pass)?;
    let mut folders = Vec::new();
    let mut unseen = 0;
    for f in &a.folders {
        match c.status(f) {
            Ok(n) => {
                unseen += n.unseen;
                folders.push(json!({ "name": f, "unseen": n.unseen, "total": n.messages }));
            }
            Err(e) => folders.push(json!({ "name": f, "error": e.to_string() })),
        }
    }
    c.logout();
    Ok(json!({ "name": a.name, "unseen": unseen, "folders": folders }))
}

impl Provider for Mail {
    fn name(&self) -> &'static str {
        "mail"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(60)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let accounts = parse_accounts(param.ok_or_else(|| anyhow!("no accounts"))?);
        if accounts.is_empty() {
            bail!("no accounts are set");
        }
        let out: Vec<Value> = accounts
            .into_iter()
            .map(|a| match a {
                Ok(a) => read_account(ctx, &a).unwrap_or_else(|e| json!({ "name": a.name, "error": ctx.secrets.redact(&e.to_string()) })),
                Err(e) => json!({ "name": "?", "error": e }),
            })
            .collect();
        Ok(json!({ "accounts": out }))
    }
}

pub fn register(reg: &mut Registry) {
    reg.register_provider(Box::new(Mail));
}

#[cfg(test)]
mod tests {
    use super::super::testutil::ctx;
    use super::*;
    use crate::platform::{MemSecretStore, SecretStore};
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::Arc;

    /// Fake IMAP server: one session per connection; returns `(port, log of commands)`.
    fn imap_stub() -> (u16, Arc<std::sync::Mutex<Vec<String>>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log2 = log.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                let log = log2.clone();
                std::thread::spawn(move || {
                    let mut r = BufReader::new(s.try_clone().unwrap());
                    s.write_all(b"* OK stub ready\r\n").unwrap();
                    let mut line = String::new();
                    while r.read_line(&mut line).unwrap_or(0) > 0 {
                        let cmd = line.trim().to_string();
                        line.clear();
                        log.lock().unwrap().push(cmd.clone());
                        let (tag, rest) = cmd.split_once(' ').unwrap_or((&cmd, ""));
                        let reply = if rest.starts_with("LOGIN") {
                            if rest.contains("hunter2") { format!("{tag} OK done\r\n") } else { format!("{tag} NO bad\r\n") }
                        } else if rest.starts_with("STATUS \"INBOX\"") {
                            format!("* STATUS \"INBOX\" (MESSAGES 10 UNSEEN 4)\r\n{tag} OK done\r\n")
                        } else if rest.starts_with("STATUS \"Work\"") {
                            format!("* STATUS \"Work\" (MESSAGES 3 UNSEEN 1)\r\n{tag} OK done\r\n")
                        } else if rest.starts_with("STATUS") {
                            format!("{tag} NO nope\r\n")
                        } else if rest.starts_with("LOGOUT") {
                            let _ = s.write_all(format!("* BYE\r\n{tag} OK bye\r\n").as_bytes());
                            return;
                        } else {
                            format!("{tag} BAD\r\n")
                        };
                        s.write_all(reply.as_bytes()).unwrap();
                    }
                });
            }
        });
        (port, log)
    }

    #[test]
    fn counts_per_account_and_folder() {
        let (port, log) = imap_stub();
        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemSecretStore::new());
        secrets.set("pw", Some("hunter2".into())).unwrap();
        secrets.set("badpw", Some("wrong".into())).unwrap();
        let c = ctx(dir.path(), secrets);
        let accounts = format!(
            "Home|127.0.0.1:{port}|me@x.org|pw|INBOX, Work,Missing|0\nBad|127.0.0.1:{port}|me|badpw||0\nNoSecret|127.0.0.1:{port}|me|absent||0\nRemote|mail.example.com|me|pw||0"
        );
        let v = Mail.sample(&c, Some(&accounts)).unwrap();
        let a = v["accounts"].as_array().unwrap();
        assert_eq!(a[0]["unseen"], 5);
        assert_eq!(a[0]["folders"][1]["total"], 3);
        assert!(a[0]["folders"][2]["error"].as_str().unwrap().contains("Missing"));
        assert_eq!(a[1]["error"], "login refused");
        assert!(a[2]["error"].as_str().unwrap().contains("not set"));
        assert!(a[3]["error"].as_str().unwrap().contains("only allowed for localhost"));
        let all = log.lock().unwrap().join("\n");
        assert!(!all.contains("SELECT") && !all.contains("FETCH") && !all.contains("STORE"), "counts only: {all}");
        assert!(!v.to_string().contains("hunter2"));
    }

    #[test]
    fn account_lines_are_parsed() {
        let r = parse_accounts("A|imap.gmail.com|a@gmail.com|gm|INBOX,Work\n\nbroken\nB|h:1143|u|s||0");
        assert_eq!(r.len(), 3);
        let a = r[0].as_ref().unwrap();
        assert_eq!((a.port, a.tls, a.folders.len()), (993, true, 2));
        assert!(r[1].is_err());
        assert_eq!(r[2].as_ref().unwrap().port, 1143);
        assert!(!r[2].as_ref().unwrap().tls);
    }
}
