//! Reconnect backoff: 1 s, 2 s, 4 s, then capped (PROTOCOL.md section 3).

use std::time::Duration;

/// Doubling backoff with a cap.
#[derive(Debug, Clone)]
pub struct Backoff {
    base: Duration,
    max: Duration,
    attempt: u32,
}

impl Backoff {
    pub fn new(base: Duration, max: Duration) -> Self {
        Backoff {
            base,
            max,
            attempt: 0,
        }
    }

    /// The protocol default: 1 s base, 10 s cap.
    pub fn protocol_default() -> Self {
        Self::new(Duration::from_secs(1), Duration::from_secs(10))
    }

    /// Delay before the next attempt; advances the sequence.
    pub fn next_delay(&mut self) -> Duration {
        let factor = 1u32.checked_shl(self.attempt.min(16)).unwrap_or(u32::MAX);
        self.attempt = self.attempt.saturating_add(1);
        self.base
            .checked_mul(factor)
            .map_or(self.max, |d| d.min(self.max))
    }

    /// Call after a successful connection.
    pub fn reset(&mut self) {
        self.attempt = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_sequence() {
        let mut b = Backoff::protocol_default();
        let got: Vec<u64> = (0..6).map(|_| b.next_delay().as_secs()).collect();
        assert_eq!(got, [1, 2, 4, 8, 10, 10]);
    }

    #[test]
    fn reset_restarts() {
        let mut b = Backoff::protocol_default();
        b.next_delay();
        b.next_delay();
        b.reset();
        assert_eq!(b.next_delay(), Duration::from_secs(1));
    }

    #[test]
    fn never_overflows() {
        let mut b = Backoff::protocol_default();
        for _ in 0..200 {
            assert!(b.next_delay() <= Duration::from_secs(10));
        }
    }
}
