//! Global bandwidth limiter shared by every HTTP connection (token bucket with debt).

use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug)]
struct Bucket {
    /// Bytes per second; `None` = unlimited.
    rate: Option<u64>,
    /// Available tokens; negative while in debt after a large chunk.
    tokens: f64,
    last: Instant,
}

#[derive(Debug)]
pub struct Limiter {
    bucket: Mutex<Bucket>,
}

impl Default for Limiter {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Limiter {
    pub fn new(rate: Option<u64>) -> Self {
        Self {
            bucket: Mutex::new(Bucket {
                rate: rate.filter(|r| *r > 0),
                tokens: rate.unwrap_or(0) as f64 / 4.0,
                last: Instant::now(),
            }),
        }
    }

    pub fn set_rate(&self, rate: Option<u64>) {
        let mut bucket = self.lock();
        bucket.rate = rate.filter(|r| *r > 0);
        bucket.tokens = bucket.tokens.min(Self::capacity(bucket.rate));
        bucket.last = Instant::now();
    }

    pub fn rate(&self) -> Option<u64> {
        self.lock().rate
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Bucket> {
        self.bucket
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Burst allowance: a quarter second of traffic.
    fn capacity(rate: Option<u64>) -> f64 {
        rate.map_or(0.0, |r| r as f64 / 4.0)
    }

    /// Time the caller must wait before `bytes` more may be consumed; reserves the bytes.
    fn reserve(&self, bytes: u64) -> Duration {
        let mut bucket = self.lock();
        let Some(rate) = bucket.rate else {
            return Duration::ZERO;
        };
        let now = Instant::now();
        let elapsed = now.duration_since(bucket.last).as_secs_f64();
        bucket.last = now;
        bucket.tokens = (bucket.tokens + elapsed * rate as f64).min(Self::capacity(Some(rate)));
        bucket.tokens -= bytes as f64;
        if bucket.tokens >= 0.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64(-bucket.tokens / rate as f64)
        }
    }

    /// Wait until `bytes` may be consumed under the current limit.
    pub async fn acquire(&self, bytes: u64) {
        let wait = self.reserve(bytes);
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unlimited_never_waits() {
        let limiter = Limiter::new(None);
        let start = Instant::now();
        for _ in 0..1000 {
            limiter.acquire(1 << 20).await;
        }
        assert!(start.elapsed() < Duration::from_millis(100));
    }

    #[tokio::test]
    async fn limited_rate_is_enforced() {
        let limiter = Limiter::new(Some(200_000));
        let start = Instant::now();
        for _ in 0..20 {
            limiter.acquire(20_000).await;
        }
        // 400 kB at 200 kB/s with a 50 kB burst: at least ~1.5 s.
        let elapsed = start.elapsed();
        assert!(elapsed >= Duration::from_millis(1400), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(4), "{elapsed:?}");
    }

    #[tokio::test]
    async fn rate_can_change_at_runtime() {
        let limiter = Limiter::new(Some(1000));
        assert_eq!(limiter.rate(), Some(1000));
        limiter.set_rate(None);
        assert_eq!(limiter.rate(), None);
        limiter.set_rate(Some(0));
        assert_eq!(limiter.rate(), None);
    }
}
