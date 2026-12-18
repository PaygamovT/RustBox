//! Keyboard shortcuts and window focus for the Control Deck widgets (Windows `SendInput`).
//!
//! Safety: a shortcut is parsed from the widget's *current* options (never from the request), only
//! ctrl / alt / shift plus one ordinary key are allowed (never the Windows key), user shortcuts need
//! a modifier or an F key (a bare letter would type text), and a few system combinations are refused.

use std::sync::Arc;

use anyhow::{anyhow, bail, Result};

/// A parsed shortcut: modifiers (in `ctrl, alt, shift` order) and one key name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Combo {
    pub mods: Vec<&'static str>,
    pub key: String,
}

impl Combo {
    pub fn names(&self) -> Vec<String> {
        self.mods.iter().map(|m| (*m).to_string()).chain([self.key.clone()]).collect()
    }
}

const NAMED: &[&str] = &[
    "enter", "esc", "tab", "space", "backspace", "left", "right", "up", "down", "pageup", "pagedown", "home", "end",
];

fn valid_key(k: &str) -> bool {
    let b = k.as_bytes();
    (b.len() == 1 && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit()))
        || NAMED.contains(&k)
        || (k.starts_with('f') && k[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)))
}

/// `"ctrl+shift+m"` -> a [`Combo`]. `strict` (shortcuts typed in the widget's settings) demands a
/// modifier or an F key and refuses system combinations; the fixed keys of the widgets themselves
/// (a presentation's `b`) use `strict = false`.
pub fn parse_combo(text: &str, strict: bool) -> Result<Combo> {
    let lower = text.trim().to_lowercase();
    if lower.is_empty() {
        bail!("no shortcut is assigned");
    }
    let parts: Vec<&str> = lower.split('+').map(str::trim).collect();
    let (key, held) = parts.split_last().ok_or_else(|| anyhow!("empty shortcut"))?;
    let mut mods: Vec<&'static str> = Vec::new();
    for m in held {
        let name = match *m {
            "ctrl" | "control" => "ctrl",
            "alt" | "option" => "alt",
            "shift" => "shift",
            other => bail!("'{other}' is not a modifier the widget may press (ctrl, alt, shift)"),
        };
        if mods.contains(&name) {
            bail!("modifier '{name}' is repeated");
        }
        mods.push(name);
    }
    let order = |m: &&str| ["ctrl", "alt", "shift"].iter().position(|x| x == m).unwrap_or(9);
    mods.sort_by_key(order);
    let key = if *key == "escape" { "esc" } else if *key == "return" { "enter" } else { key };
    if !valid_key(key) {
        bail!("'{key}' is not a key the widget may press");
    }
    if strict {
        let fkey = key.len() > 1 && key.starts_with('f') && key[1..].parse::<u8>().is_ok();
        if mods.is_empty() && !fkey {
            bail!("a shortcut needs ctrl, alt or shift (or an F key)");
        }
        let has = |m: &str| mods.contains(&m);
        let denied = (key == "f4" && has("alt"))
            || (key == "esc" && (has("ctrl")))
            || (key == "tab" && has("alt"))
            || (key == "esc" && has("alt"));
        if denied {
            bail!("that shortcut is a system shortcut and is not allowed");
        }
    }
    Ok(Combo { mods, key: key.to_string() })
}

/// What really touches the desktop; tests swap it for a recorder.
pub trait Desktop: Send + Sync {
    fn press(&self, combo: &Combo) -> Result<()>;
    /// Bring the first visible window of one of these processes (names without `.exe`) to the front.
    fn focus(&self, processes: &[String]) -> Result<()>;
}

pub fn system() -> Arc<dyn Desktop> {
    Arc::new(Sys)
}

/// `"Zoom, ms-teams"` -> process names (letters, digits, `_ . -`, at most 8).
pub fn parse_processes(text: &str) -> Result<Vec<String>> {
    let v: Vec<String> = text.split(',').map(|s| s.trim().trim_end_matches(".exe").to_string()).filter(|s| !s.is_empty()).collect();
    if v.len() > 8 {
        bail!("too many window names");
    }
    for n in &v {
        if n.len() > 64 || !n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')) {
            bail!("'{n}' is not a process name");
        }
    }
    Ok(v)
}

struct Sys;

#[cfg(windows)]
mod sys {
    use super::*;
    use windows::core::{BOOL, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    fn vk(name: &str) -> Option<(u16, bool)> {
        let b = name.as_bytes();
        if b.len() == 1 {
            return Some(match b[0] {
                c @ b'a'..=b'z' => (u16::from(c.to_ascii_uppercase()), false),
                c @ b'0'..=b'9' => (u16::from(c), false),
                _ => return None,
            });
        }
        if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()).filter(|n| (1..=12).contains(n)) {
            return Some((0x6F + n, false));
        }
        Some(match name {
            "enter" => (0x0D, false),
            "esc" => (0x1B, false),
            "tab" => (0x09, false),
            "space" => (0x20, false),
            "backspace" => (0x08, false),
            "pageup" => (0x21, true),
            "pagedown" => (0x22, true),
            "end" => (0x23, true),
            "home" => (0x24, true),
            "left" => (0x25, true),
            "up" => (0x26, true),
            "right" => (0x27, true),
            "down" => (0x28, true),
            "shift" => (0x10, false),
            "ctrl" => (0x11, false),
            "alt" => (0x12, false),
            _ => return None,
        })
    }

    fn key(code: u16, ext: bool, up: bool) -> INPUT {
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if ext {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(code), wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
        }
    }

    pub fn press(c: &Combo) -> Result<()> {
        let codes: Option<Vec<(u16, bool)>> = c.names().iter().map(|k| vk(k)).collect();
        let codes = codes.ok_or_else(|| anyhow!("unknown key"))?;
        let mut v: Vec<INPUT> = codes.iter().map(|(c, e)| key(*c, *e, false)).collect();
        v.extend(codes.iter().rev().map(|(c, e)| key(*c, *e, true)));
        let n = unsafe { SendInput(&v, std::mem::size_of::<INPUT>() as i32) };
        if n as usize != v.len() {
            bail!("the computer refused the input (an app running as administrator ignores it)");
        }
        Ok(())
    }

    struct Search {
        names: Vec<String>,
        found: Option<HWND>,
    }

    fn process_stem(pid: u32) -> Option<String> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 520];
            let mut len = buf.len() as u32;
            let r = QueryFullProcessImageNameW(h, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut len);
            let _ = CloseHandle(h);
            r.ok()?;
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            let file = path.rsplit(['\\', '/']).next()?;
            Some(file.strip_suffix(".exe").or_else(|| file.strip_suffix(".EXE")).unwrap_or(file).to_string())
        }
    }

    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> BOOL {
        let s = &mut *(lp.0 as *mut Search);
        if !IsWindowVisible(hwnd).as_bool() || GetWindowTextLengthW(hwnd) == 0 {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if let Some(stem) = process_stem(pid) {
            if s.names.iter().any(|n| n.eq_ignore_ascii_case(&stem)) {
                s.found = Some(hwnd);
                return BOOL(0);
            }
        }
        BOOL(1)
    }

    pub fn focus(names: &[String]) -> Result<()> {
        // names are tried in the given order so a preferred app wins over a fallback
        for n in names {
            let mut s = Search { names: vec![n.clone()], found: None };
            unsafe {
                let _ = EnumWindows(Some(each), LPARAM(&mut s as *mut Search as isize));
                if let Some(h) = s.found {
                    if IsIconic(h).as_bool() {
                        let _ = ShowWindow(h, SW_RESTORE);
                    }
                    // a tap on Alt lets a background process take the foreground
                    let _ = SendInput(&[key(0x12, false, false), key(0x12, false, true)], std::mem::size_of::<INPUT>() as i32);
                    if SetForegroundWindow(h).as_bool() {
                        std::thread::sleep(std::time::Duration::from_millis(200));
                        return Ok(());
                    }
                    bail!("Windows would not bring {n} to the front");
                }
            }
        }
        bail!("no open window of {}", names.join(" / "))
    }
}

#[cfg(windows)]
impl Desktop for Sys {
    fn press(&self, combo: &Combo) -> Result<()> {
        sys::press(combo)
    }
    fn focus(&self, processes: &[String]) -> Result<()> {
        sys::focus(processes)
    }
}

#[cfg(not(windows))]
impl Desktop for Sys {
    fn press(&self, _: &Combo) -> Result<()> {
        bail!("unsupported: sending shortcuts to the computer is only available on Windows")
    }
    fn focus(&self, _: &[String]) -> Result<()> {
        bail!("unsupported: focusing windows is only available on Windows")
    }
}

#[cfg(test)]
pub mod recorder {
    use super::*;
    use std::sync::Mutex;

    /// Remembers what would have been pressed or focused.
    #[derive(Default)]
    pub struct Recorder {
        pub log: Mutex<Vec<String>>,
        pub fail_focus: bool,
    }
    impl Desktop for Recorder {
        fn press(&self, c: &Combo) -> Result<()> {
            self.log.lock().unwrap().push(format!("key:{}", c.names().join("+")));
            Ok(())
        }
        fn focus(&self, p: &[String]) -> Result<()> {
            if self.fail_focus {
                bail!("no open window of {}", p.join(" / "));
            }
            self.log.lock().unwrap().push(format!("focus:{}", p.join("/")));
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combos_are_normalised() {
        let c = parse_combo(" Shift + Ctrl + M ", true).unwrap();
        assert_eq!(c.names(), ["ctrl", "shift", "m"]);
        assert_eq!(parse_combo("f5", true).unwrap().names(), ["f5"]);
        assert!(parse_combo("alt+escape", true).unwrap_err().to_string().contains("system"));
        assert_eq!(parse_combo("b", false).unwrap().names(), ["b"]);
    }

    #[test]
    fn dangerous_or_unknown_shortcuts_are_refused() {
        for bad in ["", "m", "win+d", "cmd+c", "alt+f4", "ctrl+shift+esc", "ctrl+esc", "alt+tab", "ctrl+ctrl+a", "ctrl+delete", "ctrl+f13", "ctrl+", "ctrl+ab"] {
            assert!(parse_combo(bad, true).is_err(), "{bad} must be refused");
        }
    }

    #[test]
    fn process_names_are_checked() {
        assert_eq!(parse_processes("Zoom, ms-teams.exe").unwrap(), ["Zoom", "ms-teams"]);
        assert!(parse_processes("a b").is_err());
        assert!(parse_processes("..\\evil").is_err());
        assert!(parse_processes("").unwrap().is_empty());
    }
}
