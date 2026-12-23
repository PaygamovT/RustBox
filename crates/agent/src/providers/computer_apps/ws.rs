//! A tiny blocking WebSocket client (RFC 6455) for `ws://` addresses on the local network.
//!
//! Only what obs-websocket needs: the opening handshake with a sub-protocol, masked text frames
//! out, text / ping / close frames in (fragments are joined), a read deadline. No `wss://`.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use crate::providers::web_accounts::tls::Stream;

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

/// SHA-1 (only for the handshake's `Sec-WebSocket-Accept`; not used for anything secret).
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for (i, b) in chunk.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (hv, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *hv = hv.wrapping_add(v);
        }
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

/// `Sec-WebSocket-Accept` for a `Sec-WebSocket-Key`.
pub fn accept_key(key: &str) -> String {
    base64(&sha1(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()))
}

/// `ws://host[:port][/path]` -> `(host, port, path)`.
pub fn parse_url(url: &str) -> Result<(String, u16, String)> {
    let rest = url
        .strip_prefix("ws://")
        .ok_or_else(|| anyhow!("only ws:// addresses are supported"))?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || h.starts_with('[') => (h, p.parse::<u16>().context("bad port")?),
        _ => (hostport, 80),
    };
    let host = host.trim_matches(|c| c == '[' || c == ']');
    if host.is_empty() {
        bail!("no host in the address");
    }
    Ok((host.to_string(), port, path))
}

pub struct WsClient {
    stream: Stream,
    buf: Vec<u8>,
}

impl WsClient {
    /// Connect and do the opening handshake (`protocol` is offered as the sub-protocol).
    pub fn connect(url: &str, protocol: &str, timeout: Duration) -> Result<WsClient> {
        let (host, port, path) = parse_url(url)?;
        let addr = (host.as_str(), port)
            .to_socket_addrs()
            .context("cannot resolve the address")?
            .next()
            .ok_or_else(|| anyhow!("cannot resolve the address"))?;
        let stream = TcpStream::connect_timeout(&addr, timeout).context("cannot connect")?;
        stream.set_nodelay(true).ok();
        stream.set_write_timeout(Some(timeout)).ok();
        stream.set_read_timeout(Some(timeout)).ok();
        Self::handshake(Stream::Plain(stream), &format!("{host}:{port}"), &path, protocol)
    }

    /// Upgrade an already connected (and optionally authenticated TLS) stream.
    pub fn handshake(mut stream: Stream, authority: &str, path: &str, protocol: &str) -> Result<WsClient> {
        let mut raw = [0u8; 16];
        rand::fill(&mut raw[..]);
        let key = base64(&raw);
        let protocol_header = if protocol.is_empty() { String::new() } else { format!("Sec-WebSocket-Protocol: {protocol}\r\n") };
        let req = format!("GET {path} HTTP/1.1\r\nHost: {authority}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n{protocol_header}\r\n");
        stream.write_all(req.as_bytes())?;
        // Read the response head byte-wise up to the blank line so no frame bytes are lost.
        let mut head = Vec::new();
        let mut one = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if head.len() > 8192 {
                bail!("handshake answer too long");
            }
            if stream.read(&mut one).context("no handshake answer")? == 0 {
                bail!("the server closed the connection");
            }
            head.push(one[0]);
        }
        let text = String::from_utf8_lossy(&head).to_string();
        if !text.starts_with("HTTP/1.1 101") {
            bail!("the server did not accept the WebSocket upgrade");
        }
        let accept = text
            .lines()
            .find_map(|l| l.strip_prefix("Sec-WebSocket-Accept:").or_else(|| l.strip_prefix("sec-websocket-accept:")))
            .map(str::trim)
            .unwrap_or("");
        if accept != accept_key(&key) {
            bail!("bad Sec-WebSocket-Accept");
        }
        Ok(WsClient { stream, buf: Vec::new() })
    }

    fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<()> {
        let mut f = vec![0x80 | opcode];
        let n = payload.len();
        if n < 126 {
            f.push(0x80 | n as u8);
        } else if n <= 0xFFFF {
            f.push(0x80 | 126);
            f.extend_from_slice(&(n as u16).to_be_bytes());
        } else {
            f.push(0x80 | 127);
            f.extend_from_slice(&(n as u64).to_be_bytes());
        }
        let mut mask = [0u8; 4];
        rand::fill(&mut mask[..]);
        f.extend_from_slice(&mask);
        f.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.stream.write_all(&f)?;
        Ok(())
    }

    pub fn send_text(&mut self, text: &str) -> Result<()> {
        self.send_frame(0x1, text.as_bytes())
    }

    pub fn close(&mut self) {
        let _ = self.send_frame(0x8, &[]);
        let _ = self.stream.tcp().shutdown(std::net::Shutdown::Both);
    }

    fn fill(&mut self, need: usize, deadline: Instant) -> Result<()> {
        while self.buf.len() < need {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                bail!("timed out");
            }
            self.stream.set_read_timeout(Some(left.max(Duration::from_millis(1))));
            let mut tmp = [0u8; 4096];
            match self.stream.read(&mut tmp) {
                Ok(0) => bail!("the server closed the connection"),
                Ok(n) => self.buf.extend_from_slice(&tmp[..n]),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => bail!("timed out"),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    /// Next text message (pings are answered, other frames skipped) within `timeout`.
    pub fn recv_text(&mut self, timeout: Duration) -> Result<String> {
        let deadline = Instant::now() + timeout;
        let mut msg: Vec<u8> = Vec::new();
        loop {
            self.fill(2, deadline)?;
            let (b0, b1) = (self.buf[0], self.buf[1]);
            let fin = b0 & 0x80 != 0;
            let opcode = b0 & 0x0F;
            let masked = b1 & 0x80 != 0;
            let (len_bytes, mut len) = match b1 & 0x7F {
                126 => {
                    self.fill(4, deadline)?;
                    (2, u64::from(u16::from_be_bytes([self.buf[2], self.buf[3]])))
                }
                127 => {
                    self.fill(10, deadline)?;
                    let mut a = [0u8; 8];
                    a.copy_from_slice(&self.buf[2..10]);
                    (8, u64::from_be_bytes(a))
                }
                n => (0, u64::from(n)),
            };
            if len > 4 * 1024 * 1024 {
                bail!("frame too large");
            }
            let head = 2 + len_bytes + if masked { 4 } else { 0 };
            len += head as u64;
            self.fill(len as usize, deadline)?;
            let mut payload = self.buf[head..len as usize].to_vec();
            if masked {
                let m = [self.buf[head - 4], self.buf[head - 3], self.buf[head - 2], self.buf[head - 1]];
                for (i, b) in payload.iter_mut().enumerate() {
                    *b ^= m[i % 4];
                }
            }
            self.buf.drain(..len as usize);
            match opcode {
                0x0..=0x2 => {
                    msg.extend_from_slice(&payload);
                    if msg.len() > 4 * 1024 * 1024 {
                        bail!("message too large");
                    }
                    if fin {
                        return String::from_utf8(msg).map_err(|_| anyhow!("message is not text"));
                    }
                }
                0x8 => bail!("the server closed the connection"),
                0x9 => {
                    let _ = self.send_frame(0xA, &payload);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_and_accept_key_match_rfc_vectors() {
        let hex: String = sha1(b"abc").iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(accept_key("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[test]
    fn urls() {
        assert_eq!(parse_url("ws://127.0.0.1:4455").unwrap(), ("127.0.0.1".into(), 4455, "/".into()));
        assert_eq!(parse_url("ws://pc.local/x").unwrap(), ("pc.local".into(), 80, "/x".into()));
        assert!(parse_url("wss://a").is_err());
        assert!(parse_url("http://a").is_err());
        assert!(parse_url("ws://:4455").is_err());
    }

    #[test]
    fn base64_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }
}
