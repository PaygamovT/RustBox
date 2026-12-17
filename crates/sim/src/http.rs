//! A tiny HTTP/1.1 client (Connection: close) over plain TCP or pinned TLS, written
//! independently of hyper/reqwest so it cross-checks the agent's wire behaviour.

use std::net::SocketAddr;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

use crate::tls::pinned_client_config;
use crate::{Error, Target};

pub trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}
pub type BoxIo = Box<dyn Io>;

/// A fully read response.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    /// Header names lowercased.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        let n = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| *k == n)
            .map(|(_, v)| v.as_str())
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json<T: serde::de::DeserializeOwned>(&self) -> Result<T, Error> {
        serde_json::from_slice(&self.body)
            .map_err(|e| Error::Protocol(format!("bad JSON ({e}): {}", self.text())))
    }

    /// `error` field of an error body, if any.
    pub fn error_message(&self) -> Option<String> {
        let v: serde_json::Value = serde_json::from_slice(&self.body).ok()?;
        v.get("error")?.as_str().map(str::to_string)
    }
}

/// Parsed response head plus whatever body bytes were already read.
pub struct Head {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub leftover: Vec<u8>,
}

impl Head {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn is_chunked(&self) -> bool {
        self.header("transfer-encoding")
            .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
    }
}

pub async fn connect(target: &Target, connect_timeout: Duration) -> Result<BoxIo, Error> {
    let tcp = timeout(connect_timeout, TcpStream::connect(target.addr()))
        .await
        .map_err(|_| Error::Timeout("connect"))??;
    let _ = tcp.set_nodelay(true);
    match target {
        Target::Plain(_) => Ok(Box::new(tcp)),
        Target::Pinned { addr, fingerprint } => {
            let cfg = pinned_client_config(fingerprint)?;
            let name = rustls::pki_types::ServerName::IpAddress(addr.ip().into());
            let tls = timeout(connect_timeout, TlsConnector::from(cfg).connect(name, tcp))
                .await
                .map_err(|_| Error::Timeout("tls handshake"))?
                .map_err(|e| Error::Tls(e.to_string()))?;
            Ok(Box::new(tls))
        }
    }
}

pub async fn write_request(
    io: &mut BoxIo,
    addr: SocketAddr,
    method: &str,
    path: &str,
    key: Option<&str>,
    body: Option<&[u8]>,
) -> Result<(), Error> {
    let mut req =
        format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nAccept: */*\r\n");
    if let Some(k) = key {
        req.push_str(&format!("{}: {k}\r\n", rustbox_protocol::KEY_HEADER));
    }
    match body {
        Some(b) => req.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            b.len()
        )),
        None if method == "POST" || method == "PUT" => req.push_str("Content-Length: 0\r\n\r\n"),
        None => req.push_str("\r\n"),
    }
    io.write_all(req.as_bytes()).await?;
    if let Some(b) = body {
        io.write_all(b).await?;
    }
    io.flush().await?;
    Ok(())
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

pub async fn read_head(io: &mut BoxIo) -> Result<Head, Error> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let end = loop {
        if let Some(i) = find(&buf, b"\r\n\r\n") {
            break i;
        }
        let n = io.read(&mut tmp).await?;
        if n == 0 {
            return Err(Error::Protocol(
                "connection closed before response head".into(),
            ));
        }
        buf.extend_from_slice(&tmp[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..end]).into_owned();
    let leftover = buf[end + 4..].to_vec();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| Error::Protocol(format!("bad status line '{status_line}'")))?;
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    Ok(Head {
        status,
        headers,
        leftover,
    })
}

enum ChunkState {
    Size,
    Data(usize),
    DataEnd,
    Trailer,
    Done,
}

/// Incremental `Transfer-Encoding: chunked` decoder.
pub struct ChunkDecoder {
    buf: Vec<u8>,
    state: ChunkState,
}

impl Default for ChunkDecoder {
    fn default() -> Self {
        ChunkDecoder {
            buf: Vec::new(),
            state: ChunkState::Size,
        }
    }
}

impl ChunkDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_done(&self) -> bool {
        matches!(self.state, ChunkState::Done)
    }

    /// Feed raw bytes, appending decoded payload bytes to `out`.
    pub fn feed(&mut self, input: &[u8], out: &mut Vec<u8>) -> Result<(), Error> {
        self.buf.extend_from_slice(input);
        loop {
            match self.state {
                ChunkState::Size => {
                    let Some(i) = find(&self.buf, b"\r\n") else {
                        return Ok(());
                    };
                    let line = String::from_utf8_lossy(&self.buf[..i]).into_owned();
                    let hex = line.split(';').next().unwrap_or("").trim();
                    let n = usize::from_str_radix(hex, 16)
                        .map_err(|_| Error::Protocol(format!("bad chunk size '{line}'")))?;
                    self.buf.drain(..i + 2);
                    self.state = if n == 0 {
                        ChunkState::Trailer
                    } else {
                        ChunkState::Data(n)
                    };
                }
                ChunkState::Data(n) => {
                    if self.buf.is_empty() {
                        return Ok(());
                    }
                    let take = n.min(self.buf.len());
                    out.extend(self.buf.drain(..take));
                    self.state = if take == n {
                        ChunkState::DataEnd
                    } else {
                        ChunkState::Data(n - take)
                    };
                }
                ChunkState::DataEnd => {
                    if self.buf.len() < 2 {
                        return Ok(());
                    }
                    self.buf.drain(..2);
                    self.state = ChunkState::Size;
                }
                ChunkState::Trailer => {
                    let Some(i) = find(&self.buf, b"\r\n") else {
                        return Ok(());
                    };
                    self.buf.drain(..i + 2);
                    if i == 0 {
                        self.state = ChunkState::Done;
                    }
                }
                ChunkState::Done => return Ok(()),
            }
        }
    }
}

pub async fn read_body(io: &mut BoxIo, head: Head) -> Result<Vec<u8>, Error> {
    if head.status == 304 || head.status == 204 {
        return Ok(Vec::new());
    }
    let mut tmp = [0u8; 8192];
    if head.is_chunked() {
        let mut dec = ChunkDecoder::new();
        let mut out = Vec::new();
        dec.feed(&head.leftover, &mut out)?;
        while !dec.is_done() {
            let n = io.read(&mut tmp).await?;
            if n == 0 {
                return Err(Error::Protocol(
                    "connection closed inside chunked body".into(),
                ));
            }
            dec.feed(&tmp[..n], &mut out)?;
        }
        return Ok(out);
    }
    let len: Option<usize> = head.header("content-length").and_then(|v| v.parse().ok());
    let mut body = head.leftover;
    loop {
        if len.is_some_and(|l| body.len() >= l) {
            break;
        }
        let n = io.read(&mut tmp).await?;
        if n == 0 {
            if len.is_some_and(|l| body.len() < l) {
                return Err(Error::Protocol("connection closed before full body".into()));
            }
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    Ok(body)
}

/// One request, one response, then the connection is dropped.
pub async fn request(
    target: &Target,
    method: &str,
    path: &str,
    key: Option<&str>,
    body: Option<&[u8]>,
    io_timeout: Duration,
) -> Result<HttpResponse, Error> {
    let work = async {
        let mut io = connect(target, io_timeout).await?;
        write_request(&mut io, target.addr(), method, path, key, body).await?;
        let head = read_head(&mut io).await?;
        let (status, headers) = (head.status, head.headers.clone());
        let body = read_body(&mut io, head).await?;
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    };
    timeout(io_timeout, work)
        .await
        .map_err(|_| Error::Timeout("request"))?
}
