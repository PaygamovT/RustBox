//! A small blocking MQTT 3.1.1 client (QoS 0 publish, QoS 0/1 receive) for the MQTT and Bambu widgets.

use std::io::{ErrorKind, Read, Write};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};

use super::tls::{self, Stream, Tls};

pub const MAX_PACKET: usize = 256 * 1024;

pub struct Opts<'a> {
    pub host: &'a str,
    pub port: u16,
    pub tls: Tls,
    pub user: Option<&'a str>,
    pub pass: Option<&'a str>,
    pub client_id: &'a str,
    pub keepalive: u16,
}

#[derive(Debug, PartialEq)]
pub enum Packet {
    Publish { topic: String, payload: Vec<u8> },
    Other,
}

pub struct Conn {
    s: Stream,
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn put_len(out: &mut Vec<u8>, mut n: usize) {
    loop {
        let mut b = (n % 128) as u8;
        n /= 128;
        if n > 0 {
            b |= 0x80;
        }
        out.push(b);
        if n == 0 {
            break;
        }
    }
}

/// `CONNECT` packet bytes.
pub fn connect_packet(o: &Opts) -> Vec<u8> {
    let mut body = Vec::new();
    put_str(&mut body, "MQTT");
    body.push(4);
    let mut flags = 0x02u8; // clean session
    if o.user.is_some() {
        flags |= 0x80;
    }
    if o.pass.is_some() {
        flags |= 0x40;
    }
    body.push(flags);
    body.extend_from_slice(&o.keepalive.to_be_bytes());
    put_str(&mut body, o.client_id);
    if let Some(u) = o.user {
        put_str(&mut body, u);
    }
    if let Some(p) = o.pass {
        put_str(&mut body, p);
    }
    let mut out = vec![0x10];
    put_len(&mut out, body.len());
    out.extend(body);
    out
}

pub fn subscribe_packet(id: u16, filters: &[String]) -> Vec<u8> {
    let mut body = id.to_be_bytes().to_vec();
    for f in filters {
        put_str(&mut body, f);
        body.push(0);
    }
    let mut out = vec![0x82];
    put_len(&mut out, body.len());
    out.extend(body);
    out
}

pub fn publish_packet(topic: &str, payload: &[u8], retain: bool) -> Vec<u8> {
    let mut body = Vec::new();
    put_str(&mut body, topic);
    body.extend_from_slice(payload);
    let mut out = vec![0x30 | u8::from(retain)];
    put_len(&mut out, body.len());
    out.extend(body);
    out
}

/// MQTT topic filter match (`+` one level, `#` the rest).
pub fn topic_matches(filter: &str, topic: &str) -> bool {
    let mut f = filter.split('/');
    let mut t = topic.split('/');
    loop {
        match (f.next(), t.next()) {
            (Some("#"), _) => return true,
            (Some("+"), Some(_)) => {}
            (Some(a), Some(b)) if a == b => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

pub fn valid_publish_topic(t: &str) -> bool {
    !t.is_empty() && t.len() <= 512 && !t.contains(['+', '#', '\0']) && !t.starts_with('$')
}

impl Conn {
    pub fn connect(o: &Opts, timeout: Duration) -> Result<Conn> {
        let s = tls::connect(o.host, o.port, o.tls, timeout)?;
        let mut c = Conn { s };
        c.s.write_all(&connect_packet(o)).map_err(|_| anyhow!("connection lost"))?;
        match c.read_packet(timeout)? {
            Some((0x20, b)) if b.len() == 2 => match b[1] {
                0 => Ok(c),
                4 | 5 => bail!("the broker refused the credentials"),
                n => bail!("the broker refused the connection (code {n})"),
            },
            _ => bail!("no valid answer from the broker"),
        }
    }

    /// Next raw packet `(first byte, body)`; `None` when nothing arrived within `wait`.
    fn read_packet(&mut self, wait: Duration) -> Result<Option<(u8, Vec<u8>)>> {
        self.s.set_read_timeout(Some(wait.max(Duration::from_millis(10))));
        let mut first = [0u8; 1];
        match self.s.read(&mut first) {
            Ok(0) => bail!("connection closed"),
            Ok(_) => {}
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => return Ok(None),
            Err(_) => bail!("connection lost"),
        }
        self.s.set_read_timeout(Some(Duration::from_secs(5)));
        let (mut len, mut mult) = (0usize, 1usize);
        for _ in 0..4 {
            let mut b = [0u8; 1];
            self.s.read_exact(&mut b).map_err(|_| anyhow!("connection lost"))?;
            len += (b[0] & 0x7f) as usize * mult;
            mult *= 128;
            if b[0] & 0x80 == 0 {
                break;
            }
        }
        if len > MAX_PACKET {
            bail!("packet too large");
        }
        let mut body = vec![0u8; len];
        self.s.read_exact(&mut body).map_err(|_| anyhow!("connection lost"))?;
        Ok(Some((first[0], body)))
    }

    /// Read one packet; PUBLISH with QoS 1 is acknowledged.
    pub fn next(&mut self, wait: Duration) -> Result<Option<Packet>> {
        let Some((h, b)) = self.read_packet(wait)? else {
            return Ok(None);
        };
        if h >> 4 != 3 {
            return Ok(Some(Packet::Other));
        }
        let qos = (h >> 1) & 3;
        if b.len() < 2 {
            bail!("bad packet");
        }
        let tl = u16::from_be_bytes([b[0], b[1]]) as usize;
        if b.len() < 2 + tl {
            bail!("bad packet");
        }
        let topic = String::from_utf8_lossy(&b[2..2 + tl]).into_owned();
        let mut at = 2 + tl;
        if qos > 0 {
            if b.len() < at + 2 {
                bail!("bad packet");
            }
            let ack = [0x40, 2, b[at], b[at + 1]];
            at += 2;
            let _ = self.s.write_all(&ack);
        }
        Ok(Some(Packet::Publish { topic, payload: b[at..].to_vec() }))
    }

    pub fn subscribe(&mut self, filters: &[String]) -> Result<()> {
        self.s.write_all(&subscribe_packet(1, filters)).map_err(|_| anyhow!("connection lost"))
    }

    pub fn publish(&mut self, topic: &str, payload: &[u8], retain: bool) -> Result<()> {
        self.s.write_all(&publish_packet(topic, payload, retain)).map_err(|_| anyhow!("connection lost"))
    }

    pub fn ping(&mut self) -> Result<()> {
        self.s.write_all(&[0xC0, 0]).map_err(|_| anyhow!("connection lost"))
    }

    pub fn disconnect(mut self) {
        let _ = self.s.write_all(&[0xE0, 0]);
        let _ = self.s.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_match() {
        assert!(topic_matches("a/b", "a/b"));
        assert!(topic_matches("a/+/c", "a/x/c"));
        assert!(topic_matches("a/#", "a/x/y"));
        assert!(topic_matches("#", "q"));
        assert!(!topic_matches("a/b", "a/b/c"));
        assert!(!topic_matches("a/+", "a"));
        assert!(!topic_matches("a/+/c", "a/x/d"));
    }

    #[test]
    fn packets_are_encoded() {
        let p = publish_packet("t", b"hi", true);
        assert_eq!(p, vec![0x31, 5, 0, 1, b't', b'h', b'i']);
        let s = subscribe_packet(1, &["a/#".into()]);
        assert_eq!(s, vec![0x82, 8, 0, 1, 0, 3, b'a', b'/', b'#', 0]);
        let c = connect_packet(&Opts { host: "h", port: 1, tls: Tls::None, user: Some("u"), pass: Some("p"), client_id: "id", keepalive: 30 });
        assert_eq!(c[0], 0x10);
        assert_eq!(&c[2..8], &[0, 4, b'M', b'Q', b'T', b'T']);
        assert_eq!(c[9], 0xC2);
        let mut big = Vec::new();
        put_len(&mut big, 321);
        assert_eq!(big, vec![0xC1, 0x02]);
    }

    #[test]
    fn publish_topics_are_checked() {
        assert!(valid_publish_topic("home/light/set"));
        assert!(!valid_publish_topic("home/#"));
        assert!(!valid_publish_topic("$SYS/x"));
        assert!(!valid_publish_topic(""));
    }
}
