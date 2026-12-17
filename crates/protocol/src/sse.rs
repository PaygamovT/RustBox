//! Server-sent events: typed events, formatting, and an incremental parser.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::feed::FeedEvent;
use crate::info::Info;
use crate::platform::WidgetDataEvent;
use crate::state::State;

/// `page` event payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageEvent {
    pub page: String,
}

/// Typed SSE event.
#[derive(Debug, Clone, PartialEq)]
pub enum SseEvent {
    Hello(Info),
    Stats(State),
    Config(Config),
    Page(PageEvent),
    Feed(FeedEvent),
    WidgetData(WidgetDataEvent),
}

impl SseEvent {
    /// Event name on the wire.
    pub fn name(&self) -> &'static str {
        match self {
            SseEvent::Hello(_) => "hello",
            SseEvent::Stats(_) => "stats",
            SseEvent::Config(_) => "config",
            SseEvent::Page(_) => "page",
            SseEvent::Feed(_) => "feed",
            SseEvent::WidgetData(_) => "widget_data",
        }
    }

    /// JSON payload (compact, single line).
    pub fn data_json(&self) -> String {
        let r = match self {
            SseEvent::Hello(v) => serde_json::to_string(v),
            SseEvent::Stats(v) => serde_json::to_string(v),
            SseEvent::Config(v) => serde_json::to_string(v),
            SseEvent::Page(v) => serde_json::to_string(v),
            SseEvent::Feed(v) => serde_json::to_string(v),
            SseEvent::WidgetData(v) => serde_json::to_string(v),
        };
        r.expect("protocol types always serialize")
    }

    /// `event: <name>\ndata: <json>\n\n`
    pub fn to_sse_string(&self) -> String {
        format!("event: {}\ndata: {}\n\n", self.name(), self.data_json())
    }
}

/// The keepalive comment sent every 15 s.
pub const KEEPALIVE: &str = ": keepalive\n\n";

/// Error from [`parse_sse_event`].
#[derive(Debug)]
pub enum SseError {
    UnknownEvent(String),
    Json(serde_json::Error),
}

impl fmt::Display for SseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SseError::UnknownEvent(n) => write!(f, "unknown SSE event '{n}'"),
            SseError::Json(e) => write!(f, "bad SSE data: {e}"),
        }
    }
}

impl std::error::Error for SseError {}

impl From<serde_json::Error> for SseError {
    fn from(e: serde_json::Error) -> Self {
        SseError::Json(e)
    }
}

/// Decode a named event with its JSON data.
pub fn parse_sse_event(name: &str, data: &str) -> Result<SseEvent, SseError> {
    Ok(match name {
        "hello" => SseEvent::Hello(serde_json::from_str(data)?),
        "stats" => SseEvent::Stats(serde_json::from_str(data)?),
        "config" => SseEvent::Config(serde_json::from_str(data)?),
        "page" => SseEvent::Page(serde_json::from_str(data)?),
        "feed" => SseEvent::Feed(serde_json::from_str(data)?),
        "widget_data" => SseEvent::WidgetData(serde_json::from_str(data)?),
        other => return Err(SseError::UnknownEvent(other.to_string())),
    })
}

/// A dispatched but undecoded SSE message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawSseEvent {
    /// Event name; `message` when none was given.
    pub event: String,
    /// Data lines joined with `\n`.
    pub data: String,
}

impl RawSseEvent {
    /// Decode with [`parse_sse_event`].
    pub fn parse(&self) -> Result<SseEvent, SseError> {
        parse_sse_event(&self.event, &self.data)
    }
}

/// Incremental SSE parser. Feed arbitrary chunks; get completed events.
#[derive(Debug, Default)]
pub struct SseParser {
    buf: String,
    event: Option<String>,
    data: Option<String>,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append a chunk and return all events completed by it.
    pub fn push(&mut self, chunk: &str) -> Vec<RawSseEvent> {
        self.buf.push_str(chunk);
        let mut out = Vec::new();
        let mut pos = 0;
        loop {
            let rest = &self.buf[pos..];
            let Some(i) = rest.find(['\n', '\r']) else {
                break;
            };
            let bytes = rest.as_bytes();
            let mut next = i + 1;
            if bytes[i] == b'\r' {
                if next == bytes.len() {
                    // Might be the first half of \r\n; wait for more input.
                    break;
                }
                if bytes[next] == b'\n' {
                    next += 1;
                }
            }
            let line = rest[..i].to_string();
            pos += next;
            if let Some(ev) = self.line(&line) {
                out.push(ev);
            }
        }
        self.buf.drain(..pos);
        out
    }

    fn line(&mut self, line: &str) -> Option<RawSseEvent> {
        if line.is_empty() {
            let event = self.event.take();
            let data = self.data.take()?;
            return Some(RawSseEvent {
                event: event.unwrap_or_else(|| "message".into()),
                data,
            });
        }
        if line.starts_with(':') {
            return None;
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "event" => self.event = Some(value.to_string()),
            "data" => match &mut self.data {
                Some(d) => {
                    d.push('\n');
                    d.push_str(value);
                }
                None => self.data = Some(value.to_string()),
            },
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_events() -> Vec<SseEvent> {
        vec![
            SseEvent::Hello(Info {
                pc: "x".into(),
                ..Info::default()
            }),
            SseEvent::Stats(State {
                ev: 7,
                ..State::default()
            }),
            SseEvent::Config(Config::default()),
            SseEvent::Page(PageEvent {
                page: "home".into(),
            }),
            SseEvent::Feed(FeedEvent {
                id: "weather:Paris".into(),
                rev: 12,
                t: 1_760_000_000_000,
                ok: true,
                error: None,
                data: serde_json::json!({"temp": 7.5}),
            }),
            SseEvent::WidgetData(WidgetDataEvent {
                page: "home".into(),
                widget: "w1".into(),
                rev: 2,
                data: serde_json::json!({"items": ["a"]}),
            }),
        ]
    }

    #[test]
    fn format() {
        let e = SseEvent::Page(PageEvent {
            page: "home".into(),
        });
        assert_eq!(
            e.to_sse_string(),
            "event: page\ndata: {\"page\":\"home\"}\n\n"
        );
    }

    #[test]
    fn feed_and_widget_data_format() {
        let e = SseEvent::Feed(FeedEvent {
            id: "demo".into(),
            rev: 1,
            t: 5,
            ok: false,
            error: Some("boom".into()),
            data: serde_json::Value::Null,
        });
        assert_eq!(
            e.to_sse_string(),
            "event: feed\ndata: {\"id\":\"demo\",\"rev\":1,\"t\":5,\"ok\":false,\"error\":\"boom\",\"data\":null}\n\n"
        );
        let w = SseEvent::WidgetData(WidgetDataEvent {
            page: "p".into(),
            widget: "w".into(),
            rev: 3,
            data: serde_json::json!({}),
        });
        assert_eq!(
            w.to_sse_string(),
            "event: widget_data\ndata: {\"page\":\"p\",\"widget\":\"w\",\"rev\":3,\"data\":{}}\n\n"
        );
        assert!(matches!(
            parse_sse_event("future_event", "{}"),
            Err(SseError::UnknownEvent(_))
        ));
    }

    #[test]
    fn format_parse_round_trip() {
        for e in all_events() {
            let mut p = SseParser::new();
            let raw = p.push(&e.to_sse_string());
            assert_eq!(raw.len(), 1);
            assert_eq!(raw[0].event, e.name());
            assert_eq!(raw[0].parse().unwrap(), e);
            assert_eq!(parse_sse_event(&raw[0].event, &raw[0].data).unwrap(), e);
        }
    }

    #[test]
    fn unknown_and_bad_json() {
        assert!(matches!(
            parse_sse_event("nope", "{}"),
            Err(SseError::UnknownEvent(_))
        ));
        let e = parse_sse_event("stats", "not json").unwrap_err();
        assert!(matches!(e, SseError::Json(_)));
        assert!(!e.to_string().is_empty());
    }

    #[test]
    fn every_split_point() {
        let stream: String = all_events()
            .iter()
            .map(|e| e.to_sse_string())
            .collect::<String>()
            + KEEPALIVE;
        let expect: Vec<_> = all_events().iter().map(|e| e.name()).collect();
        for cut in 0..=stream.len() {
            if !stream.is_char_boundary(cut) {
                continue;
            }
            let mut p = SseParser::new();
            let mut got = p.push(&stream[..cut]);
            got.extend(p.push(&stream[cut..]));
            let names: Vec<_> = got.iter().map(|r| r.event.as_str()).collect();
            assert_eq!(names, expect, "cut at {cut}");
        }
    }

    #[test]
    fn char_at_a_time() {
        let stream = all_events()[1].to_sse_string();
        let mut p = SseParser::new();
        let mut got = Vec::new();
        for ch in stream.chars() {
            got.extend(p.push(&ch.to_string()));
        }
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].parse().unwrap(), all_events()[1]);
    }

    #[test]
    fn crlf_cr_and_split_crlf() {
        let mut p = SseParser::new();
        let got = p.push("event: page\r\ndata: {\"page\":\"a\"}\r\n\r\n");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].data, "{\"page\":\"a\"}");

        let mut p = SseParser::new();
        assert!(p.push("event: x\r").is_empty());
        assert!(p.push("\ndata: 1\r").is_empty());
        assert!(p.push("\n\r").is_empty());
        let got = p.push("\n");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].event, "x");
        assert_eq!(got[0].data, "1");

        let mut p = SseParser::new();
        let got = p.push("data: a\r\rdata: b\r\r");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].data, "a");
        // trailing "\r" of the final blank line is held until more input arrives
        let got = p.push("x");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].data, "b");
    }

    #[test]
    fn comments_and_keepalive() {
        let mut p = SseParser::new();
        assert!(p.push(": keepalive\n\n").is_empty());
        let got = p.push(": hi\nevent: page\n: mid\ndata: {}\n\n");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].event, "page");
    }

    #[test]
    fn multiline_data_and_defaults() {
        let mut p = SseParser::new();
        let got = p.push("data: one\ndata: two\ndata:\ndata:  three\n\n");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].event, "message");
        assert_eq!(got[0].data, "one\ntwo\n\n three");
        // no data -> no dispatch; event name does not leak
        let got = p.push("event: stale\n\ndata: x\n\n");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].event, "message");
    }

    #[test]
    fn utf8_data() {
        let mut p = SseParser::new();
        let got = p.push("data: h\u{e9}llo \u{1F600}\n\n");
        assert_eq!(got[0].data, "h\u{e9}llo \u{1F600}");
    }
}
