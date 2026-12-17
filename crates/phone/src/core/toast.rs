//! Short-lived on-screen messages (failed actions, notices).

use std::collections::VecDeque;

/// How long a toast stays visible (seconds).
pub const TOAST_SECS: f64 = 3.5;
/// At most this many toasts are kept; the oldest is dropped first.
pub const TOAST_MAX: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub text: String,
    pub until: f64,
}

/// Queue of toasts keyed on a caller-supplied clock (seconds).
#[derive(Debug, Default)]
pub struct Toasts {
    items: VecDeque<Toast>,
}

impl Toasts {
    /// Show `text` for [`TOAST_SECS`] from `now`. A repeat of the newest text just extends it.
    pub fn push(&mut self, text: impl Into<String>, now: f64) {
        let text = text.into();
        if let Some(last) = self.items.back_mut() {
            if last.text == text {
                last.until = now + TOAST_SECS;
                return;
            }
        }
        self.items.push_back(Toast {
            text,
            until: now + TOAST_SECS,
        });
        while self.items.len() > TOAST_MAX {
            self.items.pop_front();
        }
    }

    /// Drop expired toasts and return the live ones, oldest first.
    pub fn active(&mut self, now: f64) -> Vec<&Toast> {
        self.items.retain(|t| t.until > now);
        self.items.iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expire_cap_and_dedupe() {
        let mut t = Toasts::default();
        t.push("a", 0.0);
        t.push("a", 1.0);
        assert_eq!(t.active(1.0).len(), 1);
        assert_eq!(t.active(4.0).len(), 1, "extended by the repeat");
        assert!(t.active(5.0).is_empty());
        for (i, m) in ["1", "2", "3", "4"].iter().enumerate() {
            t.push(*m, 10.0 + i as f64 * 0.1);
        }
        let texts: Vec<_> = t.active(10.5).iter().map(|x| x.text.clone()).collect();
        assert_eq!(texts, ["2", "3", "4"]);
    }
}
