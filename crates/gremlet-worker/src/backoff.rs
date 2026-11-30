//! Reconnect delays: exponential with full jitter (section 4.6).

use std::time::Duration;

/// Exponential backoff with full jitter: the n-th delay is drawn uniformly
/// from zero to `min(max, min * 2^n)`.
#[derive(Clone, Debug)]
pub struct Backoff {
    min: Duration,
    max: Duration,
    attempt: u32,
}

impl Backoff {
    /// Delays capped between `min` and `max`.
    pub fn new(min: Duration, max: Duration) -> Self {
        Self {
            min,
            max: max.max(min),
            attempt: 0,
        }
    }

    /// The cap of the next delay, before jitter.
    pub fn ceiling(&self) -> Duration {
        self.min
            .saturating_mul(2u32.saturating_pow(self.attempt))
            .min(self.max)
    }

    /// The next delay.
    pub fn next_delay(&mut self) -> Duration {
        let ceiling = self.ceiling();
        self.attempt = self.attempt.saturating_add(1);
        let mut bytes = [0; 8];
        if getrandom::fill(&mut bytes).is_err() {
            return ceiling;
        }
        let fraction = u64::from_le_bytes(bytes) as f64 / u64::MAX as f64;
        ceiling.mul_f64(fraction)
    }

    /// Start over after a connection succeeded.
    pub fn reset(&mut self) {
        self.attempt = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ceiling_doubles_up_to_the_maximum_and_resets() {
        let mut backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(60));
        let mut ceilings = Vec::new();
        for _ in 0..8 {
            ceilings.push(backoff.ceiling().as_secs());
            assert!(backoff.next_delay() <= Duration::from_secs(60));
        }
        assert_eq!(ceilings, [1, 2, 4, 8, 16, 32, 60, 60]);
        backoff.reset();
        assert_eq!(backoff.ceiling(), Duration::from_secs(1));
    }
}
