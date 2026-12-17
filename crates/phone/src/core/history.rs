//! Rolling sample history for charts (about one minute at 1 Hz).

use std::collections::VecDeque;

/// Samples kept per metric.
pub const HISTORY_LEN: usize = 60;

/// Fixed-capacity ring buffer of samples, oldest first.
#[derive(Debug, Clone, PartialEq)]
pub struct History {
    cap: usize,
    buf: VecDeque<f64>,
}

impl Default for History {
    fn default() -> Self {
        Self::new(HISTORY_LEN)
    }
}

impl History {
    pub fn new(cap: usize) -> Self {
        let cap = cap.max(1);
        History {
            cap,
            buf: VecDeque::with_capacity(cap),
        }
    }

    /// Append a sample, dropping the oldest when full. Non-finite values are stored as 0.
    pub fn push(&mut self, v: f64) {
        if self.buf.len() == self.cap {
            self.buf.pop_front();
        }
        self.buf.push_back(if v.is_finite() { v } else { 0.0 });
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.cap
    }

    pub fn last(&self) -> Option<f64> {
        self.buf.back().copied()
    }

    pub fn iter(&self) -> impl Iterator<Item = f64> + '_ {
        self.buf.iter().copied()
    }

    pub fn max(&self) -> f64 {
        self.buf.iter().copied().fold(0.0, f64::max)
    }

    pub fn to_vec(&self) -> Vec<f64> {
        self.buf.iter().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_newest_and_order() {
        let mut h = History::new(3);
        assert!(h.is_empty());
        for i in 1..=5 {
            h.push(i as f64);
        }
        assert_eq!(h.to_vec(), [3.0, 4.0, 5.0]);
        assert_eq!(h.len(), 3);
        assert_eq!(h.last(), Some(5.0));
        assert_eq!(h.max(), 5.0);
    }

    #[test]
    fn default_is_sixty() {
        let mut h = History::default();
        for i in 0..100 {
            h.push(i as f64);
        }
        assert_eq!(h.len(), 60);
        assert_eq!(h.capacity(), 60);
        assert_eq!(h.iter().next(), Some(40.0));
    }

    #[test]
    fn sanitizes_and_clamps_capacity() {
        let mut h = History::new(0);
        h.push(f64::NAN);
        h.push(f64::INFINITY);
        assert_eq!(h.to_vec(), [0.0]);
        assert_eq!(h.capacity(), 1);
    }
}
