//! Key combination parser (`ctrl+shift+m`) and the Windows input injection (SendInput) with a
//! shared rate limit. The parser is pure and tested everywhere.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};

/// Virtual-key codes of one combination in press order (modifiers first).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Combo(pub Vec<u16>);

const MODS: &[(&str, u16)] = &[
    ("ctrl", 0x11),
    ("control", 0x11),
    ("shift", 0x10),
    ("alt", 0x12),
    ("win", 0x5B),
    ("meta", 0x5B),
    ("cmd", 0x5B),
    ("super", 0x5B),
];

const NAMED: &[(&str, u16)] = &[
    ("enter", 0x0D),
    ("return", 0x0D),
    ("esc", 0x1B),
    ("escape", 0x1B),
    ("tab", 0x09),
    ("space", 0x20),
    ("backspace", 0x08),
    ("delete", 0x2E),
    ("del", 0x2E),
    ("insert", 0x2D),
    ("home", 0x24),
    ("end", 0x23),
    ("pageup", 0x21),
    ("pgup", 0x21),
    ("pagedown", 0x22),
    ("pgdn", 0x22),
    ("left", 0x25),
    ("up", 0x26),
    ("right", 0x27),
    ("down", 0x28),
    ("printscreen", 0x2C),
    ("volumeup", 0xAF),
    ("volumedown", 0xAE),
    ("mute", 0xAD),
    ("playpause", 0xB3),
    ("nexttrack", 0xB0),
    ("prevtrack", 0xB1),
    ("stop", 0xB2),
    ("plus", 0xBB),
    ("minus", 0xBD),
    ("comma", 0xBC),
    ("period", 0xBE),
];

fn key_code(name: &str) -> Option<u16> {
    let n = name.trim().to_ascii_lowercase();
    if n.is_empty() {
        return None;
    }
    if let Some((_, c)) = MODS.iter().chain(NAMED).find(|(k, _)| *k == n) {
        return Some(*c);
    }
    let mut ch = n.chars();
    let first = ch.next()?;
    if ch.next().is_none() {
        return match first {
            'a'..='z' => Some(first.to_ascii_uppercase() as u16),
            '0'..='9' => Some(first as u16),
            '[' => Some(0xDB),
            ']' => Some(0xDD),
            ';' => Some(0xBA),
            '=' => Some(0xBB),
            ',' => Some(0xBC),
            '-' => Some(0xBD),
            '.' => Some(0xBE),
            '/' => Some(0xBF),
            '`' => Some(0xC0),
            '\\' => Some(0xDC),
            '\'' => Some(0xDE),
            _ => None,
        };
    }
    if let Some(num) = n.strip_prefix('f').and_then(|d| d.parse::<u16>().ok()) {
        if (1..=24).contains(&num) {
            return Some(0x6F + num);
        }
    }
    None
}

impl Combo {
    /// Parse `ctrl+shift+m`, `f13`, `ctrl++` (plus key), `alt+tab`. At most 6 keys.
    pub fn parse(s: &str) -> Result<Combo> {
        let s = s.trim();
        if s.is_empty() {
            bail!("empty key combination");
        }
        if s.ends_with('+') && !s.ends_with("++") && s != "+" {
            bail!("a combination cannot end with '+'");
        }
        // "ctrl++" means ctrl and the plus key
        let (head, tail_plus) = match s.strip_suffix("++") {
            Some(h) => (h.to_string(), true),
            None if s == "+" => (String::new(), true),
            None => (s.to_string(), false),
        };
        let mut codes = Vec::new();
        for part in head.split('+').filter(|p| !p.trim().is_empty()) {
            match key_code(part) {
                Some(c) => codes.push(c),
                None => bail!("unknown key '{}'", part.trim()),
            }
        }
        if tail_plus {
            codes.push(0xBB);
        }
        if codes.is_empty() || codes.len() > 6 {
            bail!("a combination has 1 to 6 keys");
        }
        // modifiers first, in the order given, then the rest
        let is_mod = |c: &u16| matches!(*c, 0x10 | 0x11 | 0x12 | 0x5B);
        let mut out: Vec<u16> = codes.iter().copied().filter(is_mod).collect();
        out.extend(codes.iter().copied().filter(|c| !is_mod(c)));
        Ok(Combo(out))
    }
}

/// Token-bucket-ish limiter: at most `max` events in any `window`.
pub struct Limiter {
    max: usize,
    window: Duration,
    hits: Mutex<VecDeque<Instant>>,
}

impl Limiter {
    pub const fn new(max: usize, window: Duration) -> Limiter {
        Limiter {
            max,
            window,
            hits: Mutex::new(VecDeque::new()),
        }
    }

    pub fn allow(&self) -> bool {
        self.allow_at(Instant::now())
    }

    pub fn allow_at(&self, now: Instant) -> bool {
        let mut q = self.hits.lock().unwrap_or_else(|e| e.into_inner());
        while q.front().is_some_and(|t| now.duration_since(*t) >= self.window) {
            q.pop_front();
        }
        if q.len() >= self.max {
            return false;
        }
        q.push_back(now);
        true
    }
}

/// Key presses: at most 12 per second across the agent.
pub static KEY_LIMIT: Limiter = Limiter::new(12, Duration::from_secs(1));
/// Mouse events: at most 60 per second across the agent.
pub static MOUSE_LIMIT: Limiter = Limiter::new(60, Duration::from_secs(1));

/// Windows virtual key and extended flag for a physical numeric keypad key.
pub fn numpad_code(id: &str) -> Option<(u16, bool)> {
    let vk = match id {
        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => 0x60 + u16::from(id.as_bytes()[0] - b'0'),
        "numlock" => 0x90,
        "divide" => 0x6F,
        "multiply" => 0x6A,
        "subtract" => 0x6D,
        "add" => 0x6B,
        "enter" => 0x0D,
        "decimal" => 0x6E,
        _ => return None,
    };
    Some((vk, matches!(id, "enter" | "numlock" | "divide")))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

impl Button {
    pub fn parse(s: &str) -> Option<Button> {
        match s {
            "left" => Some(Button::Left),
            "right" => Some(Button::Right),
            "middle" => Some(Button::Middle),
            _ => None,
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::{Button, Combo};
    use anyhow::{bail, Result};
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    fn is_extended(vk: u16) -> bool {
        matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x5B | 0x6F | 0x90)
    }

    fn send(inputs: &[INPUT]) -> Result<()> {
        // SAFETY: `inputs` is a valid slice of fully initialised INPUT structs.
        let n = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
        if n as usize != inputs.len() {
            bail!("the system refused the input (is a protected window in front?)");
        }
        Ok(())
    }

    fn key_input(vk: u16, up: bool) -> INPUT {
        key_input_with_flag(vk, up, is_extended(vk))
    }

    fn key_input_with_flag(vk: u16, up: bool, extended: bool) -> INPUT {
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    pub fn press(c: &Combo) -> Result<()> {
        let mut v: Vec<INPUT> = c.0.iter().map(|k| key_input(*k, false)).collect();
        v.extend(c.0.iter().rev().map(|k| key_input(*k, true)));
        send(&v)
    }

    pub fn press_numpad(id: &str) -> Result<()> {
        let (vk, ext) = super::numpad_code(id).ok_or_else(|| anyhow::anyhow!("unknown keypad key"))?;
        send(&[key_input_with_flag(vk, false, ext), key_input_with_flag(vk, true, ext)])
    }

    fn mouse_input(dx: i32, dy: i32, data: u32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: data,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    pub fn move_rel(dx: i32, dy: i32) -> Result<()> {
        send(&[mouse_input(dx, dy, 0, MOUSEEVENTF_MOVE)])
    }

    pub fn button(b: Button, down: bool) -> Result<()> {
        let f = match (b, down) {
            (Button::Left, true) => MOUSEEVENTF_LEFTDOWN,
            (Button::Left, false) => MOUSEEVENTF_LEFTUP,
            (Button::Right, true) => MOUSEEVENTF_RIGHTDOWN,
            (Button::Right, false) => MOUSEEVENTF_RIGHTUP,
            (Button::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
            (Button::Middle, false) => MOUSEEVENTF_MIDDLEUP,
        };
        send(&[mouse_input(0, 0, 0, f)])
    }

    /// Wheel notches in 1/120 units; positive = away from the user (up / right).
    pub fn wheel(dy: i32, dx: i32) -> Result<()> {
        let mut v = Vec::new();
        if dy != 0 {
            v.push(mouse_input(0, 0, dy as u32, MOUSEEVENTF_WHEEL));
        }
        if dx != 0 {
            v.push(mouse_input(0, 0, dx as u32, MOUSEEVENTF_HWHEEL));
        }
        if v.is_empty() {
            return Ok(());
        }
        send(&v)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{Button, Combo};
    use anyhow::{bail, Result};

    const NO: &str = "input injection is only supported on Windows";
    pub fn press(_: &Combo) -> Result<()> {
        bail!(NO)
    }
    pub fn press_numpad(_: &str) -> Result<()> {
        bail!(NO)
    }
    pub fn move_rel(_: i32, _: i32) -> Result<()> {
        bail!(NO)
    }
    pub fn button(_: Button, _: bool) -> Result<()> {
        bail!(NO)
    }
    pub fn wheel(_: i32, _: i32) -> Result<()> {
        bail!(NO)
    }
}

pub use imp::{button, move_rel, press, press_numpad, wheel};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_combinations() {
        assert_eq!(Combo::parse("ctrl+shift+m").unwrap().0, [0x11, 0x10, 0x4D]);
        assert_eq!(Combo::parse("M+Ctrl").unwrap().0, [0x11, 0x4D]);
        assert_eq!(Combo::parse("f13").unwrap().0, [0x7C]);
        assert_eq!(Combo::parse("alt+tab").unwrap().0, [0x12, 0x09]);
        assert_eq!(Combo::parse("ctrl++").unwrap().0, [0x11, 0xBB]);
        assert_eq!(Combo::parse("[").unwrap().0, [0xDB]);
        assert_eq!(Combo::parse("playpause").unwrap().0, [0xB3]);
    }

    #[test]
    fn keypad_has_distinct_virtual_keys() {
        assert_eq!(numpad_code("7"), Some((0x67, false)));
        assert_eq!(numpad_code("enter"), Some((0x0D, true)));
        assert_eq!(numpad_code("divide"), Some((0x6F, true)));
        assert_eq!(numpad_code("ctrl+a"), None);
    }

    #[test]
    fn rejects_garbage() {
        for bad in ["", "ctrl+", "nope", "ctrl+shift+alt+win+a+b+c", "f25", "ctrl+wat"] {
            assert!(Combo::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn limiter_caps_a_window() {
        let l = Limiter::new(3, Duration::from_secs(1));
        let t = Instant::now();
        assert!(l.allow_at(t) && l.allow_at(t) && l.allow_at(t));
        assert!(!l.allow_at(t + Duration::from_millis(500)));
        assert!(l.allow_at(t + Duration::from_millis(1100)));
    }
}
