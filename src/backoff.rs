//! Waiting longer after each failure.

use std::time::Duration;

use tokio::time::Instant;

/// Exponential backoff with jitter: each delay is a random time of up to `base * 2^n` seconds, where
/// `n` grows with every failure and starts over after a long quiet period.
pub(crate) struct ExponentialBackoff {
    base: f64,
    exp: i32,
    last: Instant,
}

impl ExponentialBackoff {
    const MAX: i32 = 10;

    pub(crate) fn new(base: f64) -> Self {
        Self { base, exp: 0, last: Instant::now() }
    }

    pub(crate) fn delay(&mut self) -> Duration {
        let interval = self.last.elapsed().as_secs_f64();
        self.last = Instant::now();
        if interval > self.base * f64::from(1 << (Self::MAX + 1)) {
            self.exp = 0;
        }
        self.exp = (self.exp + 1).min(Self::MAX);
        Duration::from_secs_f64(fastrand::f64() * self.base * f64::from(1 << self.exp))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn grows_to_a_limit_and_resets() {
        let mut backoff = ExponentialBackoff::new(1.0);
        for n in 1..20 {
            assert!(backoff.delay() <= Duration::from_secs(1 << n.min(10)));
        }
        assert_eq!(backoff.exp, 10);
        tokio::time::advance(Duration::from_secs(3000)).await;
        backoff.delay();
        assert_eq!(backoff.exp, 1);
    }
}
