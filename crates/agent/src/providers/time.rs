//! Providers of the `time` widget group: feed `calendar:<sources>` (ICS files / URLs for the
//! agenda and next-up widgets) and feed `focus` + action `focus.add` (Pomodoro focus minutes
//! per day for the focus-history widget).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};
use crate::store::write_atomic;

#[path = "calendar/ics.rs"]
pub mod ics;

const DAY_MS: i64 = 86_400_000;
/// Events from one day back (so ongoing all-day events show) up to this many days ahead.
const AHEAD_DAYS: i64 = 15;
const MAX_EVENTS: usize = 500;
const PALETTE: [&str; 8] = [
    "#4da3ff", "#4cd97a", "#ff9f43", "#c07bff", "#ff6b81", "#2dd4bf", "#facc15", "#94a3b8",
];

struct Calendar;

/// Where one calendar comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Url(String),
    File(PathBuf),
}

impl Source {
    fn parse(item: &str) -> Source {
        let t = item.trim();
        if let Some(rest) = t.strip_prefix("webcal://") {
            Source::Url(format!("https://{rest}"))
        } else if t.starts_with("http://") || t.starts_with("https://") {
            Source::Url(t.to_string())
        } else {
            Source::File(PathBuf::from(t.strip_prefix("file://").unwrap_or(t)))
        }
    }

    /// Short name for errors and calendar names; never contains a query string or secret.
    fn label(&self) -> String {
        match self {
            Source::Url(u) => u
                .split("://")
                .nth(1)
                .and_then(|r| r.split(['/', '?']).next())
                .unwrap_or("calendar")
                .to_string(),
            Source::File(p) => p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "calendar".into()),
        }
    }
}

/// Splits the feed parameter into sources; an item that is the name of a stored secret is
/// replaced by that secret's value (whitespace / `|` separated), so private URLs stay out of
/// the config.
pub fn resolve_sources(param: &str, ctx: &ProviderCtx) -> Vec<Source> {
    let mut out = Vec::new();
    for item in param.split('|').map(str::trim).filter(|s| !s.is_empty()) {
        match ctx.secrets.get(item) {
            Some(v) => out.extend(
                v.split(|c: char| c.is_whitespace() || c == '|')
                    .filter(|s| !s.is_empty())
                    .map(Source::parse),
            ),
            None => out.push(Source::parse(item)),
        }
    }
    out
}

fn load(src: &Source, ctx: &ProviderCtx) -> Result<String> {
    match src {
        Source::Url(u) => ctx.http.get_text(u, &[]).map_err(|_| anyhow!("cannot fetch")),
        Source::File(p) => std::fs::read_to_string(p).map_err(|e| anyhow!("cannot read: {}", e.kind())),
    }
}

fn colour_of(name: &str) -> &'static str {
    let h = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    PALETTE[(h as usize) % PALETTE.len()]
}

/// The feed document for `sources` at `now_ms`.
pub fn build_feed(sources: &[Source], ctx: &ProviderCtx, now_ms: i64) -> Result<Value> {
    if sources.is_empty() {
        bail!("no calendar source");
    }
    let (from, to) = (now_ms - DAY_MS, now_ms + AHEAD_DAYS * DAY_MS);
    let (mut events, mut errors, mut ok) = (Vec::new(), Vec::new(), 0);
    for src in sources {
        let label = src.label();
        match load(src, ctx) {
            Ok(text) => {
                ok += 1;
                let parsed = ics::parse(&text, from, to);
                let name = parsed.name.filter(|n| !n.trim().is_empty()).unwrap_or(label);
                let colour = colour_of(&name);
                for e in parsed.events {
                    events.push(json!({
                        "start": e.start, "end": e.end, "title": e.title, "location": e.location,
                        "calendar": name, "color": colour, "allDay": e.all_day,
                    }));
                }
            }
            Err(e) => errors.push(ctx.secrets.redact(&format!("{label}: {e}"))),
        }
    }
    if ok == 0 {
        bail!("{}", errors.join("; "));
    }
    events.sort_by_key(|e| e["start"].as_i64().unwrap_or(0));
    events.truncate(MAX_EVENTS);
    Ok(json!({ "updated": now_ms, "errors": errors, "events": events }))
}

impl Provider for Calendar {
    fn name(&self) -> &'static str {
        "calendar"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(300)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let sources = resolve_sources(param.unwrap_or(""), ctx);
        build_feed(&sources, ctx, ctx.clock.now_ms() as i64)
    }
}

// ------------------------------------------------------------------ focus minutes

const KEEP_DAYS: usize = 60;

struct Focus;

fn history_path(ctx: &ProviderCtx) -> PathBuf {
    ctx.data_dir.join("focus-history.json")
}

fn read_days(ctx: &ProviderCtx) -> BTreeMap<String, u64> {
    std::fs::read(history_path(ctx))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| {
            v["days"].as_object().map(|o| {
                o.iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_u64()?)))
                    .collect()
            })
        })
        .unwrap_or_default()
}

fn valid_day(d: &str) -> bool {
    let b = d.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

impl Provider for Focus {
    fn name(&self) -> &'static str {
        "focus"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(5)
    }
    fn sample(&self, ctx: &ProviderCtx, _param: Option<&str>) -> Result<Value> {
        Ok(json!({ "days": read_days(ctx) }))
    }
}

impl ActionHandler for Focus {
    fn actions(&self) -> &'static [&'static str] {
        &["focus.add"]
    }
    fn handle(&self, ctx: &ProviderCtx, _w: &Widget, _action: &str, args: &Value) -> Result<Value> {
        let entries = args["entries"].as_array().ok_or_else(|| anyhow!("entries missing"))?;
        let mut days = read_days(ctx);
        for e in entries.iter().take(100) {
            let day = e["day"].as_str().filter(|d| valid_day(d)).ok_or_else(|| anyhow!("bad day"))?;
            let minutes = e["minutes"].as_u64().filter(|m| (1..=600).contains(m)).ok_or_else(|| anyhow!("bad minutes"))?;
            *days.entry(day.to_string()).or_insert(0) += minutes;
        }
        while days.len() > KEEP_DAYS {
            let first = days.keys().next().cloned().unwrap_or_default();
            days.remove(&first);
        }
        write_atomic(&history_path(ctx), serde_json::to_string(&json!({ "days": days }))?.as_bytes())?;
        Ok(Value::Null)
    }
}

pub fn register(reg: &mut Registry) {
    reg.register_provider(Box::new(Calendar));
    reg.register_provider(Box::new(Focus));
    reg.register_action_handler(Box::new(Focus));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{HttpClient, MemSecretStore, WidgetDataStore};
    use crate::server::ManualClock;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;

    fn ctx(dir: &std::path::Path, now: u64) -> ProviderCtx {
        ProviderCtx {
            secrets: Arc::new(MemSecretStore::new()),
            data_dir: dir.into(),
            widget_data: Arc::new(WidgetDataStore::open(dir).unwrap()),
            http: HttpClient::default(),
            clock: Arc::new(ManualClock::new(now)),
        }
    }

    const ICS: &str = "BEGIN:VCALENDAR\r\nX-WR-CALNAME:Team\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART:20261217T140000Z\r\nDTEND:20261217T150000Z\r\nSUMMARY:Review\r\nLOCATION:Room 2\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    fn now() -> u64 {
        1_797_500_000_000 // 2026-12-17 ~09:33 UTC
    }

    fn serve(body: &'static str) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut s, _)) = l.accept() else { return };
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: text/calendar\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = s.write_all(reply.as_bytes());
            }
        });
        format!("http://{addr}/cal.ics?token=hush")
    }

    #[test]
    fn file_and_url_sources() {
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path(), now());
        std::fs::write(dir.path().join("home.ics"), ICS.replace("Review", "Dentist").replace("Team", "Home")).unwrap();
        let url = serve(ICS);
        let param = format!("{}|{}", dir.path().join("home.ics").display(), url);
        let sources = resolve_sources(&param, &c);
        assert_eq!(sources.len(), 2);
        let feed = build_feed(&sources, &c, now() as i64).unwrap();
        let ev = feed["events"].as_array().unwrap();
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0]["title"], "Dentist");
        assert_eq!(ev[0]["calendar"], "Home");
        assert_eq!(ev[1]["calendar"], "Team");
        assert_eq!(ev[1]["location"], "Room 2");
        assert!(ev[1]["color"].as_str().unwrap().starts_with('#'));
        assert_eq!(feed["errors"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn partial_failure_is_reported_without_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path(), now());
        std::fs::write(dir.path().join("ok.ics"), ICS).unwrap();
        let sources = vec![
            Source::File(dir.path().join("ok.ics")),
            Source::Url("http://127.0.0.1:1/private.ics?token=hush".into()),
        ];
        let feed = build_feed(&sources, &c, now() as i64).unwrap();
        assert_eq!(feed["events"].as_array().unwrap().len(), 1);
        let errs = feed["errors"].to_string();
        assert!(errs.contains("127.0.0.1:1"), "{errs}");
        assert!(!errs.contains("hush") && !errs.contains("private"), "{errs}");
        // every source failing is a feed error
        assert!(build_feed(&sources[1..], &c, now() as i64).is_err());
        assert!(build_feed(&[], &c, 0).is_err());
    }

    #[test]
    fn secret_names_expand_to_sources() {
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path(), now());
        c.secrets.set("work_cal", Some("https://example.com/a.ics webcal://example.com/b.ics".into())).unwrap();
        let s = resolve_sources("work_cal | /tmp/x.ics", &c);
        assert_eq!(
            s,
            vec![
                Source::Url("https://example.com/a.ics".into()),
                Source::Url("https://example.com/b.ics".into()),
                Source::File("/tmp/x.ics".into()),
            ]
        );
        assert_eq!(s[0].label(), "example.com");
    }

    #[test]
    fn focus_minutes_accumulate_and_validate() {
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path(), now());
        let w = Widget::default();
        let add = |entries: Value| Focus.handle(&c, &w, "focus.add", &json!({ "entries": entries }));
        add(json!([{"day": "2026-12-17", "minutes": 25}, {"day": "2026-12-17", "minutes": 25}])).unwrap();
        add(json!([{"day": "2026-12-16", "minutes": 50}])).unwrap();
        let d = Focus.sample(&c, None).unwrap();
        assert_eq!(d["days"]["2026-12-17"], 50);
        assert_eq!(d["days"]["2026-12-16"], 50);
        assert!(add(json!([{"day": "../x", "minutes": 25}])).is_err());
        assert!(add(json!([{"day": "2026-12-17", "minutes": 100000}])).is_err());
        assert!(Focus.handle(&c, &w, "focus.add", &json!({})).is_err());
        assert_eq!(Focus.sample(&c, None).unwrap()["days"]["2026-12-17"], 50, "bad input changed nothing");
    }

    #[test]
    fn registration_has_no_duplicates() {
        let mut r = Registry::new();
        register(&mut r);
    }
}
