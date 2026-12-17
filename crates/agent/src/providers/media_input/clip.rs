//! Clipboard text access (Windows) and the in-memory history of the clipboard widget.
//! Clipboard contents are never logged and never put into error messages.

use std::sync::Mutex;

use anyhow::Result;

pub const MAX_ITEMS: usize = 10;
pub const MAX_CHARS: usize = 4000;

/// Newest first, no duplicates.
static HISTORY: Mutex<Vec<String>> = Mutex::new(Vec::new());
static LAST_SEQ: Mutex<u32> = Mutex::new(0);

pub fn push(history: &mut Vec<String>, text: &str) {
    let t: String = text.chars().take(MAX_CHARS).collect();
    if t.trim().is_empty() {
        return;
    }
    history.retain(|h| *h != t);
    history.insert(0, t);
    history.truncate(MAX_ITEMS);
}

/// Look at the clipboard (only when it changed) and return the history, newest first.
pub fn poll() -> Result<Vec<String>> {
    let seq = imp::sequence();
    let changed = {
        let mut last = LAST_SEQ.lock().unwrap_or_else(|e| e.into_inner());
        let c = *last != seq;
        *last = seq;
        c
    };
    if changed {
        if let Some(text) = imp::read_text()? {
            push(&mut HISTORY.lock().unwrap_or_else(|e| e.into_inner()), &text);
        }
    }
    Ok(HISTORY.lock().unwrap_or_else(|e| e.into_inner()).clone())
}

/// Forget everything (recording switched off).
pub fn clear() {
    HISTORY.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

pub fn item(index: usize) -> Option<String> {
    HISTORY.lock().unwrap_or_else(|e| e.into_inner()).get(index).cloned()
}

pub fn set_text(text: &str) -> Result<()> {
    imp::write_text(text)
}

#[cfg(windows)]
mod imp {
    use anyhow::{bail, Result};
    use windows::core::w;
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;

    const CF_UNICODETEXT: u32 = 13;

    pub fn sequence() -> u32 {
        // SAFETY: no arguments.
        unsafe { GetClipboardSequenceNumber() }
    }

    fn open() -> Result<()> {
        for _ in 0..5 {
            // SAFETY: opening the clipboard for the current task.
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        bail!("the clipboard is busy")
    }

    /// Windows asks private copies (password managers) to carry one of these formats.
    fn is_private() -> bool {
        // SAFETY: clipboard is open; format registration and availability checks only.
        unsafe {
            let exclude = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
            if exclude != 0 && IsClipboardFormatAvailable(exclude).is_ok() {
                return true;
            }
            let hist = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
            if hist != 0 && IsClipboardFormatAvailable(hist).is_ok() {
                if let Ok(h) = GetClipboardData(hist) {
                    let p = GlobalLock(HGLOBAL(h.0)) as *const u32;
                    if !p.is_null() {
                        let v = *p;
                        let _ = GlobalUnlock(HGLOBAL(h.0));
                        return v == 0;
                    }
                }
            }
            false
        }
    }

    pub fn read_text() -> Result<Option<String>> {
        open()?;
        // SAFETY: the clipboard is open; the global memory is locked while read and bounded by its size.
        let out = unsafe {
            let mut out = None;
            if IsClipboardFormatAvailable(CF_UNICODETEXT).is_ok() && !is_private() {
                if let Ok(h) = GetClipboardData(CF_UNICODETEXT) {
                    let g = HGLOBAL(h.0);
                    let max = GlobalSize(g) / 2;
                    let p = GlobalLock(g) as *const u16;
                    if !p.is_null() {
                        let mut len = 0;
                        while len < max.min(200_000) && *p.add(len) != 0 {
                            len += 1;
                        }
                        out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)));
                        let _ = GlobalUnlock(g);
                    }
                }
            }
            out
        };
        // SAFETY: matches the successful OpenClipboard above.
        unsafe {
            let _ = CloseClipboard();
        }
        Ok(out)
    }

    pub fn write_text(text: &str) -> Result<()> {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        open()?;
        // SAFETY: allocate a movable block, fill it, hand ownership to the clipboard on success.
        let r = unsafe {
            (|| -> Result<()> {
                EmptyClipboard()?;
                let h = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
                let p = GlobalLock(h) as *mut u16;
                if p.is_null() {
                    bail!("cannot lock memory");
                }
                std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                let _ = GlobalUnlock(h);
                SetClipboardData(CF_UNICODETEXT, Some(HANDLE(h.0)))?;
                Ok(())
            })()
        };
        // SAFETY: matches OpenClipboard.
        unsafe {
            let _ = CloseClipboard();
        }
        r
    }
}

#[cfg(not(windows))]
mod imp {
    use anyhow::{bail, Result};
    pub fn sequence() -> u32 {
        0
    }
    pub fn read_text() -> Result<Option<String>> {
        bail!("clipboard history is only supported on Windows")
    }
    pub fn write_text(_: &str) -> Result<()> {
        bail!("clipboard is only supported on Windows")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_dedupes_and_caps() {
        let mut h = Vec::new();
        for i in 0..14 {
            push(&mut h, &format!("t{i}"));
        }
        push(&mut h, "t5");
        push(&mut h, "   ");
        assert_eq!(h.len(), MAX_ITEMS);
        assert_eq!(h[0], "t5");
        assert_eq!(h.iter().filter(|x| *x == "t5").count(), 1);
    }
}
