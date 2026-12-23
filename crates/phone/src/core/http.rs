//! A tiny HTTP/1.1 client: just enough for the agent API and SSE.
//!
//! Requests carry `Connection: close` unless the caller sets that header; bodies may be identity (with or
//! without `Content-Length`) or chunked. Everything is generic over
//! `AsyncRead + AsyncWrite` so it runs on plain TCP and on TLS alike.

use std::fmt;
use std::io;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Upper bound for a non-streaming response body.
pub const MAX_BODY: usize = 8 * 1024 * 1024;
const MAX_HEAD: usize = 64 * 1024;

#[derive(Debug)]
pub enum HttpError {
    Io(io::Error),
    Timeout,
    Protocol(&'static str),
    /// Non-2xx status with the body text (usually `{"error": ...}`).
    Status(u16, String),
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HttpError::Io(e) => write!(f, "io: {e}"),
            HttpError::Timeout => write!(f, "timeout"),
            HttpError::Protocol(m) => write!(f, "protocol: {m}"),
            HttpError::Status(c, b) => write!(f, "http {c}: {b}"),
        }
    }
}

impl std::error::Error for HttpError {}

impl From<io::Error> for HttpError {
    fn from(e: io::Error) -> Self {
        HttpError::Io(e)
    }
}

/// Percent-encode a path segment (everything but unreserved characters).
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Serialise a request. `body` implies `Content-Type: application/json`.
pub fn build_request(
    method: &str,
    path: &str,
    host: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> Vec<u8> {
    let mut s = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nAccept: */*\r\n");
    if !headers.iter().any(|(k, _)| *k == "Connection") {
        s.push_str("Connection: close\r\n");
    }
    for (k, v) in headers {
        s.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        s.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            b.len()
        ));
    }
    s.push_str("\r\n");
    if let Some(b) = body {
        s.push_str(b);
    }
    s.into_bytes()
}

/// Parsed status line + headers (names lower-cased).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub status: u16,
    pub headers: Vec<(String, String)>,
}

impl Head {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn body_framing(&self) -> Framing {
        if self
            .header("transfer-encoding")
            .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
        {
            Framing::Chunked
        } else if let Some(n) = self.header("content-length").and_then(|v| v.parse().ok()) {
            Framing::Length(n)
        } else {
            Framing::UntilClose
        }
    }
}

/// Parse a head (without the trailing blank line).
pub fn parse_head(text: &str) -> Result<Head, HttpError> {
    let mut lines = text.split("\r\n");
    let status_line = lines.next().ok_or(HttpError::Protocol("empty head"))?;
    let mut parts = status_line.split_whitespace();
    let version = parts.next().unwrap_or("");
    if !version.starts_with("HTTP/1.") {
        return Err(HttpError::Protocol("bad status line"));
    }
    let status: u16 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or(HttpError::Protocol("bad status code"))?;
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    Ok(Head { status, headers })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    Chunked,
    Length(usize),
    UntilClose,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChunkState {
    Size,
    Data(usize),
    DataEnd,
    Trailer,
    Done,
}

/// Incremental body decoder: feed raw bytes, get body bytes.
#[derive(Debug)]
pub struct BodyDecoder {
    framing: Framing,
    remaining: usize,
    state: ChunkState,
    line: Vec<u8>,
}

impl BodyDecoder {
    pub fn new(framing: Framing) -> Self {
        BodyDecoder {
            framing,
            remaining: if let Framing::Length(n) = framing {
                n
            } else {
                0
            },
            state: ChunkState::Size,
            line: Vec::new(),
        }
    }

    /// True once the body is known to be complete (never for `UntilClose`).
    pub fn is_done(&self) -> bool {
        match self.framing {
            Framing::Length(_) => self.remaining == 0,
            Framing::Chunked => self.state == ChunkState::Done,
            Framing::UntilClose => false,
        }
    }

    /// Decode `input`, appending body bytes to `out`.
    pub fn push(&mut self, input: &[u8], out: &mut Vec<u8>) -> Result<(), HttpError> {
        match self.framing {
            Framing::UntilClose => out.extend_from_slice(input),
            Framing::Length(_) => {
                let n = input.len().min(self.remaining);
                out.extend_from_slice(&input[..n]);
                self.remaining -= n;
            }
            Framing::Chunked => self.push_chunked(input, out)?,
        }
        Ok(())
    }

    fn push_chunked(&mut self, mut input: &[u8], out: &mut Vec<u8>) -> Result<(), HttpError> {
        while !input.is_empty() {
            match self.state {
                ChunkState::Done => return Ok(()),
                ChunkState::Data(left) => {
                    let n = input.len().min(left);
                    out.extend_from_slice(&input[..n]);
                    input = &input[n..];
                    self.state = if n == left {
                        ChunkState::DataEnd
                    } else {
                        ChunkState::Data(left - n)
                    };
                }
                ChunkState::Size | ChunkState::DataEnd | ChunkState::Trailer => {
                    let b = input[0];
                    input = &input[1..];
                    if b != b'\n' {
                        self.line.push(b);
                        if self.line.len() > 1024 {
                            return Err(HttpError::Protocol("chunk line too long"));
                        }
                        continue;
                    }
                    let line = std::mem::take(&mut self.line);
                    let line = String::from_utf8_lossy(&line);
                    let line = line.trim_end_matches('\r');
                    match self.state {
                        ChunkState::Size => {
                            let hex = line.split(';').next().unwrap_or("").trim();
                            let n = usize::from_str_radix(hex, 16)
                                .map_err(|_| HttpError::Protocol("bad chunk size"))?;
                            self.state = if n == 0 {
                                ChunkState::Trailer
                            } else {
                                ChunkState::Data(n)
                            };
                        }
                        ChunkState::DataEnd => self.state = ChunkState::Size,
                        // Trailer lines until the empty line.
                        _ => {
                            if line.is_empty() {
                                self.state = ChunkState::Done;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// An open response whose head has been read; body bytes come from `read_body`.
pub struct Response<S> {
    pub head: Head,
    stream: S,
    decoder: BodyDecoder,
    /// Body bytes that arrived together with the head.
    pending: Vec<u8>,
}

/// Write `request` and read the response head.
pub async fn send<S>(mut stream: S, request: &[u8]) -> Result<Response<S>, HttpError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    stream.write_all(request).await?;
    stream.flush().await?;
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 4096];
    let end = loop {
        if let Some(i) = find_subslice(&buf, b"\r\n\r\n") {
            break i;
        }
        if buf.len() > MAX_HEAD {
            return Err(HttpError::Protocol("head too large"));
        }
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Err(HttpError::Protocol("connection closed before head"));
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = parse_head(&String::from_utf8_lossy(&buf[..end]))?;
    let mut decoder = BodyDecoder::new(head.body_framing());
    let mut pending = Vec::new();
    decoder.push(&buf[end + 4..], &mut pending)?;
    Ok(Response {
        head,
        stream,
        decoder,
        pending,
    })
}

impl<S: AsyncRead + Unpin> Response<S> {
    /// Next decoded body bytes. `Ok(None)` at the end of the body.
    pub async fn read_body(&mut self) -> Result<Option<Vec<u8>>, HttpError> {
        if !self.pending.is_empty() {
            return Ok(Some(std::mem::take(&mut self.pending)));
        }
        let mut chunk = [0u8; 4096];
        loop {
            if self.decoder.is_done() {
                return Ok(None);
            }
            let n = self.stream.read(&mut chunk).await?;
            if n == 0 {
                return match self.decoder.framing {
                    Framing::UntilClose => Ok(None),
                    _ => Err(HttpError::Protocol("connection closed mid-body")),
                };
            }
            let mut out = Vec::new();
            self.decoder.push(&chunk[..n], &mut out)?;
            if !out.is_empty() {
                return Ok(Some(out));
            }
        }
    }

    /// Read the whole body (bounded by [`MAX_BODY`]).
    pub async fn read_all(&mut self) -> Result<Vec<u8>, HttpError> {
        self.read_at_most(MAX_BODY).await
    }

    /// Read the whole body, giving up beyond `max` bytes.
    pub async fn read_at_most(&mut self, max: usize) -> Result<Vec<u8>, HttpError> {
        let mut all = Vec::new();
        while let Some(part) = self.read_body().await? {
            all.extend_from_slice(&part);
            if all.len() > max {
                return Err(HttpError::Protocol("body too large"));
            }
        }
        Ok(all)
    }
}

/// One complete request/response; non-2xx becomes `HttpError::Status`.
pub async fn request<S>(stream: S, request: &[u8], timeout: Duration) -> Result<Vec<u8>, HttpError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let fut = async {
        let mut resp = send(stream, request).await?;
        let body = resp.read_all().await?;
        if !(200..300).contains(&resp.head.status) {
            return Err(HttpError::Status(
                resp.head.status,
                String::from_utf8_lossy(&body).into_owned(),
            ));
        }
        Ok(body)
    };
    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| HttpError::Timeout)?
}

/// Like [`request`] on a connection that stays open: also returns the stream when it can carry
/// another request. `Err((e, true))` = nothing was answered, so a fresh connection may try again.
pub async fn request_keep<S>(
    stream: S,
    request: &[u8],
    timeout: Duration,
) -> Result<(Vec<u8>, Option<S>), (HttpError, bool)>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let fut = async {
        let mut resp = send(stream, request).await.map_err(|e| {
            let unanswered = matches!(
                e,
                HttpError::Io(_) | HttpError::Protocol("connection closed before head")
            );
            (e, unanswered)
        })?;
        let body = resp.read_all().await.map_err(|e| (e, false))?;
        if !(200..300).contains(&resp.head.status) {
            let text = String::from_utf8_lossy(&body).into_owned();
            return Err((HttpError::Status(resp.head.status, text), false));
        }
        let closes = resp
            .head
            .header("connection")
            .is_some_and(|v| v.eq_ignore_ascii_case("close"));
        let reusable = resp.decoder.is_done() && !closes;
        Ok((body, reusable.then_some(resp.stream)))
    };
    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| (HttpError::Timeout, false))?
}

fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_format() {
        let r = build_request(
            "POST",
            "/api/x",
            "h:1",
            &[("X-RustBox-Key", "k")],
            Some("{}"),
        );
        let s = String::from_utf8(r).unwrap();
        assert!(s.starts_with("POST /api/x HTTP/1.1\r\nHost: h:1\r\n"));
        assert!(s.contains("X-RustBox-Key: k\r\n"));
        assert!(s.contains("Content-Length: 2\r\n"));
        assert!(s.ends_with("\r\n\r\n{}"));
    }

    #[test]
    fn head_parsing() {
        let h = parse_head(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked",
        )
        .unwrap();
        assert_eq!(h.status, 200);
        assert_eq!(h.header("content-type"), Some("text/event-stream"));
        assert_eq!(h.body_framing(), Framing::Chunked);
        assert!(parse_head("garbage").is_err());
    }

    #[test]
    fn chunked_byte_at_a_time() {
        let raw = b"5\r\nhello\r\n6;ext=1\r\n world\r\n0\r\nTrailer: x\r\n\r\n";
        let mut d = BodyDecoder::new(Framing::Chunked);
        let mut out = Vec::new();
        for b in raw {
            d.push(&[*b], &mut out).unwrap();
        }
        assert_eq!(out, b"hello world");
        assert!(d.is_done());
    }

    #[test]
    fn length_and_close_framing() {
        let mut d = BodyDecoder::new(Framing::Length(3));
        let mut out = Vec::new();
        d.push(b"abcdef", &mut out).unwrap();
        assert_eq!(out, b"abc");
        assert!(d.is_done());
        let mut d = BodyDecoder::new(Framing::UntilClose);
        d.push(b"xyz", &mut Vec::new()).unwrap();
        assert!(!d.is_done());
    }

    #[test]
    fn bad_chunk_size_rejected() {
        let mut d = BodyDecoder::new(Framing::Chunked);
        assert!(d.push(b"zz\r\n", &mut Vec::new()).is_err());
    }

    #[tokio::test]
    async fn request_over_duplex() {
        let (client, mut server) = tokio::io::duplex(1024);
        tokio::spawn(async move {
            let mut buf = [0u8; 256];
            let _ = server.read(&mut buf).await;
            server
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .await
                .unwrap();
        });
        let req = build_request("GET", "/", "h", &[], None);
        let body = request(client, &req, Duration::from_secs(2)).await.unwrap();
        assert_eq!(body, b"ok");
    }

    #[tokio::test]
    async fn kept_connection_carries_a_second_request() {
        let (client, mut server) = tokio::io::duplex(1024);
        tokio::spawn(async move {
            let mut buf = [0u8; 256];
            for body in ["one", "two"] {
                let _ = server.read(&mut buf).await;
                let r = format!("HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\n{body}");
                server.write_all(r.as_bytes()).await.unwrap();
            }
        });
        let t = Duration::from_secs(2);
        let (body, stream) = request_keep(client, b"GET / HTTP/1.1\r\n\r\n", t)
            .await
            .unwrap();
        assert_eq!(body, b"one");
        let (body, stream) = request_keep(stream.unwrap(), b"GET / HTTP/1.1\r\n\r\n", t)
            .await
            .unwrap();
        assert_eq!(body, b"two");
        // the server is gone now: safe to try again elsewhere
        let (_, again) = request_keep(stream.unwrap(), b"GET / HTTP/1.1\r\n\r\n", t)
            .await
            .err()
            .unwrap();
        assert!(again);
    }

    #[tokio::test]
    async fn error_status_is_reported() {
        let (client, mut server) = tokio::io::duplex(1024);
        tokio::spawn(async move {
            let mut buf = [0u8; 256];
            let _ = server.read(&mut buf).await;
            server
                .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 5\r\n\r\nnope!")
                .await
                .unwrap();
        });
        let req = build_request("GET", "/", "h", &[], None);
        let err = request(client, &req, Duration::from_secs(2))
            .await
            .unwrap_err();
        assert!(matches!(err, HttpError::Status(401, _)));
    }
}
