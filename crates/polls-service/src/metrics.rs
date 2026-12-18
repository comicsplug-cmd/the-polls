//! In-process counters for the payment path. Aggregate only; no identifiers.

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

#[derive(Default)]
pub struct Metrics {
    pub ballots_counted: AtomicU64,
    pub refunds_requested: AtomicU64,
    pub refunds_reissued: AtomicU64,
    pub duplicate_webhooks: AtomicU64,
    pub rate_limited: AtomicU64,
}

impl Metrics {
    pub fn inc(counter: &AtomicU64) {
        counter.fetch_add(1, Ordering::Relaxed);
    }

    pub fn add(counter: &AtomicU64, value: u64) {
        counter.fetch_add(value, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> Value {
        json!({
            "ballots_counted": self.ballots_counted.load(Ordering::Relaxed),
            "refunds_requested": self.refunds_requested.load(Ordering::Relaxed),
            "refunds_reissued": self.refunds_reissued.load(Ordering::Relaxed),
            "duplicate_webhooks": self.duplicate_webhooks.load(Ordering::Relaxed),
            "rate_limited": self.rate_limited.load(Ordering::Relaxed),
        })
    }
}
