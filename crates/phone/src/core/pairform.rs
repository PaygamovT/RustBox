//! Pairing-by-code form state and its on-screen keypad (the UI toolkit has no
//! soft keyboard, so digits, `.` and `:` are drawn by us).

use rustbox_protocol::DEFAULT_LAN_PORT;

use crate::core::layout::Rect;
use crate::core::manager::ClaimRequest;
use crate::core::pairlink::parse_pair_link;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Host,
    Code,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Backspace,
    NextField,
    Submit,
}

pub const CODE_LEN: usize = 6;
const MAX_HOST_LEN: usize = 45;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairForm {
    pub host: String,
    pub code: String,
    pub field: Field,
    /// Set by a pasted link: pin this fingerprint instead of trusting on first use.
    pub fingerprint: Option<String>,
    pub port: Option<u16>,
}

impl Default for PairForm {
    fn default() -> Self {
        PairForm {
            host: String::new(),
            code: String::new(),
            field: Field::Host,
            fingerprint: None,
            port: None,
        }
    }
}

impl PairForm {
    pub fn press(&mut self, key: Key) {
        match key {
            Key::Char(c) => self.type_char(c),
            Key::Backspace => {
                match self.field {
                    Field::Host => self.host.pop(),
                    Field::Code => self.code.pop(),
                };
            }
            Key::NextField => {
                self.field = match self.field {
                    Field::Host => Field::Code,
                    Field::Code => Field::Host,
                }
            }
            Key::Submit => {}
        }
    }

    fn type_char(&mut self, c: char) {
        match self.field {
            Field::Host => {
                if (c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-'))
                    && self.host.len() < MAX_HOST_LEN
                {
                    self.host.push(c.to_ascii_lowercase());
                }
            }
            Field::Code => {
                if c.is_ascii_digit() && self.code.len() < CODE_LEN {
                    self.code.push(c);
                    // Fields are filled in order: jump to the code when typing digits there.
                }
            }
        }
    }

    /// Fill from pasted text: a `rustbox://pair?...` link, or `host` / `host:port`.
    /// Returns whether anything was recognised.
    pub fn paste(&mut self, text: &str) -> bool {
        if let Some(l) = parse_pair_link(text) {
            self.host = l.hosts[0].clone();
            self.code = l.code;
            self.port = Some(l.port);
            self.fingerprint = (!l.fingerprint.is_empty()).then_some(l.fingerprint);
            self.field = Field::Code;
            return true;
        }
        let t = text.trim();
        if !t.is_empty()
            && t.len() <= MAX_HOST_LEN
            && t.chars()
                .all(|c| c.is_ascii_alphanumeric() || ".:-".contains(c))
        {
            self.host = t.to_ascii_lowercase();
            return true;
        }
        false
    }

    /// Split `host[:port]` (a port typed after the host overrides the link's).
    fn host_and_port(&self) -> Option<(String, u16)> {
        let h = self.host.trim();
        if h.is_empty() {
            return None;
        }
        match h.rsplit_once(':') {
            Some((host, port)) if !host.is_empty() && !host.contains(':') => {
                Some((host.to_string(), port.parse().ok().filter(|p| *p != 0)?))
            }
            Some(_) => None,
            None => Some((h.to_string(), self.port.unwrap_or(DEFAULT_LAN_PORT))),
        }
    }

    pub fn can_submit(&self) -> bool {
        self.code.len() == CODE_LEN && self.host_and_port().is_some()
    }

    pub fn request(&self) -> Option<ClaimRequest> {
        if !self.can_submit() {
            return None;
        }
        let (host, port) = self.host_and_port()?;
        Some(ClaimRequest {
            hosts: vec![host],
            port,
            code: self.code.clone(),
            fingerprint: self.fingerprint.clone(),
        })
    }
}

/// Key positions: 4 columns x 4 rows.
///
/// ```text
/// 1 2 3 <-
/// 4 5 6 .
/// 7 8 9 :
/// 0 Tab [Connect]
/// ```
pub fn keypad_layout(area: Rect, gap: f32) -> Vec<(Key, Rect)> {
    let cw = (area.w - gap * 3.0) / 4.0;
    let ch = (area.h - gap * 3.0) / 4.0;
    let cell = |col: usize, row: usize, span: usize| {
        Rect::new(
            area.x + col as f32 * (cw + gap),
            area.y + row as f32 * (ch + gap),
            cw * span as f32 + gap * (span - 1) as f32,
            ch,
        )
    };
    let mut keys = Vec::new();
    for (i, c) in "123456789".chars().enumerate() {
        keys.push((Key::Char(c), cell(i % 3, i / 3, 1)));
    }
    keys.push((Key::Backspace, cell(3, 0, 1)));
    keys.push((Key::Char('.'), cell(3, 1, 1)));
    keys.push((Key::Char(':'), cell(3, 2, 1)));
    keys.push((Key::Char('0'), cell(0, 3, 1)));
    keys.push((Key::NextField, cell(1, 3, 1)));
    keys.push((Key::Submit, cell(2, 3, 2)));
    keys
}

pub fn key_at(keys: &[(Key, Rect)], x: f32, y: f32) -> Option<Key> {
    keys.iter().find(|(_, r)| r.contains(x, y)).map(|(k, _)| *k)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_str(f: &mut PairForm, s: &str) {
        for c in s.chars() {
            f.press(Key::Char(c));
        }
    }

    #[test]
    fn typing_host_and_code() {
        let mut f = PairForm::default();
        type_str(&mut f, "192.168.1.20");
        assert!(!f.can_submit());
        f.press(Key::NextField);
        type_str(&mut f, "12345a6789");
        assert_eq!(f.code, "123456", "digits only, max 6");
        assert!(f.can_submit());
        let r = f.request().unwrap();
        assert_eq!(r.hosts, ["192.168.1.20"]);
        assert_eq!(r.port, 8766);
        assert_eq!(r.fingerprint, None);
    }

    #[test]
    fn backspace_and_toggle() {
        let mut f = PairForm::default();
        type_str(&mut f, "10.0");
        f.press(Key::Backspace);
        assert_eq!(f.host, "10.0".trim_end_matches('0'));
        f.press(Key::NextField);
        f.press(Key::Backspace);
        assert_eq!(f.field, Field::Code);
        f.press(Key::NextField);
        assert_eq!(f.field, Field::Host);
    }

    #[test]
    fn explicit_port() {
        let mut f = PairForm {
            host: "10.0.0.2:9000".into(),
            code: "123456".into(),
            ..PairForm::default()
        };
        assert_eq!(f.request().unwrap().port, 9000);
        f.host = "10.0.0.2:".into();
        assert!(!f.can_submit());
        f.host = "a:b:1".into();
        assert!(!f.can_submit());
        f.host = ":80".into();
        assert!(!f.can_submit());
    }

    #[test]
    fn paste_link_pins_fingerprint() {
        let mut f = PairForm::default();
        assert!(
            f.paste("rustbox://pair?pc=X&fp=AB12&port=9000&hosts=10.0.0.5,10.0.0.6&code=654321")
        );
        assert!(f.can_submit());
        let r = f.request().unwrap();
        assert_eq!(
            (r.hosts[0].as_str(), r.port, r.code.as_str()),
            ("10.0.0.5", 9000, "654321")
        );
        assert_eq!(r.fingerprint.as_deref(), Some("ab12"));
    }

    #[test]
    fn paste_host_and_garbage() {
        let mut f = PairForm::default();
        assert!(f.paste(" 192.168.0.9 "));
        assert_eq!(f.host, "192.168.0.9");
        assert!(!f.paste("hello world!"));
        assert!(!f.paste(""));
    }

    #[test]
    fn keypad_geometry() {
        let area = Rect::new(0.0, 0.0, 400.0, 300.0);
        let keys = keypad_layout(area, 4.0);
        assert_eq!(keys.len(), 15);
        for (_, r) in &keys {
            assert!(r.x >= 0.0 && r.right() <= 400.001 && r.bottom() <= 300.001);
        }
        // no overlaps
        for (i, (_, a)) in keys.iter().enumerate() {
            for (_, b) in &keys[i + 1..] {
                let overlap =
                    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom();
                assert!(!overlap, "{a:?} overlaps {b:?}");
            }
        }
        let k = keys[0].1;
        assert_eq!(key_at(&keys, k.x + 1.0, k.y + 1.0), Some(Key::Char('1')));
        let submit = keys.iter().find(|(k, _)| *k == Key::Submit).unwrap().1;
        assert_eq!(
            key_at(&keys, submit.right() - 1.0, submit.y + 1.0),
            Some(Key::Submit)
        );
        assert_eq!(key_at(&keys, -5.0, 0.0), None);
    }
}
