use std::collections::VecDeque;
use std::time::{Duration, Instant};

use dashmap::DashMap;

#[derive(Debug)]
pub struct RateLimiter {
    max_attempts: usize,
    window: Duration,
    buckets: DashMap<String, VecDeque<Instant>>,
}

impl RateLimiter {
    pub fn new(max_attempts: usize, window: Duration) -> Self {
        Self {
            max_attempts,
            window,
            buckets: DashMap::new(),
        }
    }

    pub fn check_and_record(&self, key: &str) -> bool {
        let now = Instant::now();
        let mut entry = self.buckets.entry(key.to_owned()).or_default();
        while let Some(&front) = entry.front() {
            if now.duration_since(front) > self.window {
                entry.pop_front();
            } else {
                break;
            }
        }
        if entry.len() >= self.max_attempts {
            return false;
        }
        entry.push_back(now);
        true
    }

    pub fn reset(&self, key: &str) {
        self.buckets.remove(key);
    }

    pub fn attempt_count(&self, key: &str) -> usize {
        let now = Instant::now();
        let Some(mut entry) = self.buckets.get_mut(key) else {
            return 0;
        };
        while let Some(&front) = entry.front() {
            if now.duration_since(front) > self.window {
                entry.pop_front();
            } else {
                break;
            }
        }
        entry.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_window_limit() {
        let rl = RateLimiter::new(2, Duration::from_secs(60));
        assert!(rl.check_and_record("1.2.3.4"));
        assert!(rl.check_and_record("1.2.3.4"));
        assert!(!rl.check_and_record("1.2.3.4"));
        rl.reset("1.2.3.4");
        assert!(rl.check_and_record("1.2.3.4"));
    }
}
