//! Sliding one-second window rate limiter keyed by string.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

pub struct RateLimiter {
    limit: usize,
    hits: Mutex<HashMap<String, VecDeque<u64>>>,
}

impl RateLimiter {
    /// At most `limit_per_sec` calls per key in any 1000 ms window.
    pub fn new(limit_per_sec: usize) -> RateLimiter {
        RateLimiter {
            limit: limit_per_sec,
            hits: Mutex::new(HashMap::new()),
        }
    }

    /// Record a call at `now_ms`; false = over the limit (and not recorded).
    pub fn allow(&self, key: &str, now_ms: u64) -> bool {
        let mut map = self.hits.lock().unwrap();
        if map.len() > 1024 {
            map.retain(|_, q| q.back().is_some_and(|t| now_ms.saturating_sub(*t) < 1000));
        }
        let q = map.entry(key.to_string()).or_default();
        while q.front().is_some_and(|t| now_ms.saturating_sub(*t) >= 1000) {
            q.pop_front();
        }
        if q.len() >= self.limit {
            return false;
        }
        q.push_back(now_ms);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_and_keys() {
        let r = RateLimiter::new(3);
        assert!(r.allow("a", 0) && r.allow("a", 10) && r.allow("a", 20));
        assert!(!r.allow("a", 30));
        assert!(r.allow("b", 30), "keys are independent");
        assert!(!r.allow("a", 999));
        assert!(r.allow("a", 1000), "oldest hit expired");
        assert!(r.allow("a", 1010) && r.allow("a", 1020));
        assert!(!r.allow("a", 1030));
    }
}
