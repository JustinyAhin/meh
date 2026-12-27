use std::{
    collections::HashMap,
    hash::Hash,
    time::{Duration, Instant},
};

const RETRY_DELAY: Duration = Duration::from_secs(60 * 60);
const GIVE_UP_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

struct FailureWindow {
    first: Instant,
    last: Instant,
}

pub struct RetryBackoff<K>(HashMap<K, FailureWindow>);

impl<K> Default for RetryBackoff<K> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<K: Eq + Hash> RetryBackoff<K> {
    pub fn record_failure(&mut self, what: K, now: Instant) {
        let times = self.0.entry(what).or_insert(FailureWindow {
            first: now,
            last: now,
        });
        times.last = now;
    }

    pub fn clear(&mut self, what: &K) {
        self.0.remove(what);
    }

    pub fn is_backing_off(&self, what: &K, now: Instant) -> bool {
        let times = self.0.get(what);
        times.is_some_and(|it| now.saturating_duration_since(it.last) < RETRY_DELAY)
    }

    pub fn has_failed(&self, what: &K) -> bool {
        self.0.contains_key(what)
    }

    pub fn is_within_retry_window(&self, what: &K, now: Instant) -> bool {
        let times = self.0.get(what);
        times.is_some_and(|it| now.saturating_duration_since(it.first) < GIVE_UP_AFTER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_item_backs_off_for_an_hour_and_expires_after_a_day() {
        let (mut backoff, start) = (RetryBackoff::default(), Instant::now());
        assert!(!backoff.is_backing_off(&1, start) && !backoff.is_within_retry_window(&1, start));
        backoff.record_failure(1, start);
        assert!(backoff.is_backing_off(&1, start + RETRY_DELAY / 2));
        let later = start + RETRY_DELAY;
        assert!(!backoff.is_backing_off(&1, later));
        backoff.record_failure(1, later);
        assert!(backoff.is_backing_off(&1, later) && backoff.is_within_retry_window(&1, later));
        assert!(!backoff.is_within_retry_window(&1, start + GIVE_UP_AFTER));
        backoff.clear(&1);
        assert!(!backoff.is_backing_off(&1, later));
    }
}
