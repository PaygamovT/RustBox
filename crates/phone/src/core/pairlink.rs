//! `rustbox://pair?pc=<name>&fp=<fingerprint>&port=<p>&hosts=<h1,h2>&code=<code>`

use rustbox_protocol::DEFAULT_LAN_PORT;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PairLink {
    pub pc: String,
    pub fingerprint: String,
    pub port: u16,
    pub hosts: Vec<String>,
    pub code: String,
}

/// Parse a pairing link; `None` if it is not one or lacks hosts/code.
pub fn parse_pair_link(link: &str) -> Option<PairLink> {
    let rest = link.trim().strip_prefix("rustbox://pair")?;
    let query = rest.strip_prefix('?')?;
    let mut out = PairLink {
        port: DEFAULT_LAN_PORT,
        ..PairLink::default()
    };
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let v = percent_decode(v);
        match k {
            "pc" => out.pc = v,
            "fp" => out.fingerprint = normalize_fingerprint(&v),
            "port" => out.port = v.parse().ok().filter(|p| *p != 0)?,
            "hosts" => {
                out.hosts = v
                    .split(',')
                    .map(str::trim)
                    .filter(|h| !h.is_empty())
                    .map(String::from)
                    .collect()
            }
            "code" => out.code = v,
            _ => {}
        }
    }
    (!out.hosts.is_empty() && !out.code.is_empty()).then_some(out)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok();
                if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    out.push(v);
                    i += 3;
                    continue;
                }
                out.push(b'%');
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Normalise user/QR supplied fingerprints: strip separators, lower-case.
pub fn normalize_fingerprint(fp: &str) -> String {
    fp.chars()
        .filter(char::is_ascii_hexdigit)
        .collect::<String>()
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_link() {
        let l = parse_pair_link(
            "rustbox://pair?pc=DESKTOP%2DX&fp=AB:CD&port=8766&hosts=192.168.1.20,10.0.0.5&code=123456",
        )
        .unwrap();
        assert_eq!(l.pc, "DESKTOP-X");
        assert_eq!(l.fingerprint, "abcd");
        assert_eq!(l.port, 8766);
        assert_eq!(l.hosts, ["192.168.1.20", "10.0.0.5"]);
        assert_eq!(l.code, "123456");
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_pair_link("https://x").is_none());
        assert!(parse_pair_link("rustbox://pair").is_none());
        assert!(parse_pair_link("rustbox://pair?hosts=a").is_none());
        assert!(parse_pair_link("rustbox://pair?hosts=a&code=1&port=0").is_none());
    }

    #[test]
    fn percent_edge_cases() {
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(percent_decode("a+b%41"), "a bA");
        assert_eq!(percent_decode("%"), "%");
    }
}
