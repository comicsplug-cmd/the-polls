//! In-process sliding-window rate limiter.
//!
//! Design constraints learned from the previous implementation:
//! - Each namespace has its own key cap and window, so attacker-controlled
//!   keys (for example Paystack callback references) can never fill the table
//!   used by admin login or vote initialisation.
//! - Cleanup uses each namespace's own window, never the caller's window.
//! - Hitting a namespace cap fails closed for *new keys in that namespace only*;
//!   existing keys and other namespaces keep working.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Limits for one namespace.
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub max_hits: usize,
    pub window: Duration,
    pub max_keys: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Namespace {
    VoteInit,
    AdminLogin,
    AdminOAuth,
    CallbackIp,
    CallbackReference,
    ReceiptLookup,
}

impl Namespace {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VoteInit => "vote_init",
            Self::AdminLogin => "admin_login",
            Self::AdminOAuth => "admin_oauth",
            Self::CallbackIp => "callback_ip",
            Self::CallbackReference => "callback_ref",
            Self::ReceiptLookup => "receipt_lookup",
        }
    }

    pub const fn policy(self) -> Policy {
        match self {
            Self::VoteInit => Policy {
                max_hits: 12,
                window: Duration::from_secs(300),
                max_keys: 20_000,
            },
            Self::AdminLogin => Policy {
                max_hits: 5,
                window: Duration::from_secs(600),
                max_keys: 10_000,
            },
            Self::AdminOAuth => Policy {
                max_hits: 20,
                window: Duration::from_secs(600),
                max_keys: 10_000,
            },
            Self::CallbackIp => Policy {
                max_hits: 120,
                window: Duration::from_secs(60),
                max_keys: 20_000,
            },
            Self::CallbackReference => Policy {
                max_hits: 10,
                window: Duration::from_secs(60),
                max_keys: 10_000,
            },
            Self::ReceiptLookup => Policy {
                max_hits: 120,
                window: Duration::from_secs(60),
                max_keys: 20_000,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimited {
    /// How long until the caller may retry.
    pub retry_after: Duration,
}

#[derive(Default)]
struct NamespaceState {
    buckets: HashMap<String, VecDeque<Instant>>,
}

pub struct RateLimiter {
    namespaces: Mutex<HashMap<&'static str, NamespaceState>>,
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl RateLimiter {
    pub fn new() -> Self {
        Self {
            namespaces: Mutex::new(HashMap::new()),
        }
    }

    /// Check and record one hit at `now`. Returns Err with the retry delay when
    /// the key is over its limit or the namespace key table is full.
    pub fn check_at(
        &self,
        namespace: Namespace,
        key: &str,
        now: Instant,
    ) -> Result<(), RateLimited> {
        let policy = namespace.policy();
        let mut guard = match self.namespaces.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let state = guard.entry(namespace.as_str()).or_default();

        if state.buckets.contains_key(key) {
            let hits = state.buckets.get_mut(key).expect("checked above");
            prune(hits, now, policy.window);
            if hits.len() >= policy.max_hits {
                let retry_after = hits
                    .front()
                    .map(|first| policy.window.saturating_sub(now.duration_since(*first)))
                    .unwrap_or(policy.window);
                return Err(RateLimited { retry_after });
            }
            hits.push_back(now);
            return Ok(());
        }

        // New key: prune expired buckets from this namespace before deciding
        // whether the table is full. Uses this namespace's own window.
        if state.buckets.len() >= policy.max_keys {
            state.buckets.retain(|_, hits| {
                prune(hits, now, policy.window);
                !hits.is_empty()
            });
            if state.buckets.len() >= policy.max_keys {
                return Err(RateLimited {
                    retry_after: policy.window,
                });
            }
        }
        let mut hits = VecDeque::with_capacity(1);
        hits.push_back(now);
        state.buckets.insert(key.to_owned(), hits);
        Ok(())
    }

    pub fn check(&self, namespace: Namespace, key: &str) -> Result<(), RateLimited> {
        self.check_at(namespace, key, Instant::now())
    }
}

fn prune(hits: &mut VecDeque<Instant>, now: Instant, window: Duration) {
    while let Some(front) = hits.front() {
        if now.saturating_duration_since(*front) >= window {
            hits.pop_front();
        } else {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_limit_and_reports_retry_after() {
        let limiter = RateLimiter::new();
        let start = Instant::now();
        for i in 0..5 {
            assert!(
                limiter
                    .check_at(
                        Namespace::AdminLogin,
                        "1.2.3.4",
                        start + Duration::from_secs(i)
                    )
                    .is_ok()
            );
        }
        let denied = limiter
            .check_at(
                Namespace::AdminLogin,
                "1.2.3.4",
                start + Duration::from_secs(10),
            )
            .unwrap_err();
        assert!(denied.retry_after <= Duration::from_secs(600));
        assert!(denied.retry_after > Duration::from_secs(500));
    }

    #[test]
    fn window_expiry_restores_access() {
        let limiter = RateLimiter::new();
        let start = Instant::now();
        for _ in 0..5 {
            assert!(limiter.check_at(Namespace::AdminLogin, "ip", start).is_ok());
        }
        assert!(
            limiter
                .check_at(
                    Namespace::AdminLogin,
                    "ip",
                    start + Duration::from_secs(599)
                )
                .is_err()
        );
        assert!(
            limiter
                .check_at(
                    Namespace::AdminLogin,
                    "ip",
                    start + Duration::from_secs(600)
                )
                .is_ok()
        );
    }

    #[test]
    fn namespaces_are_isolated() {
        let limiter = RateLimiter::new();
        let start = Instant::now();
        // Exhaust one callback reference bucket.
        for _ in 0..10 {
            assert!(
                limiter
                    .check_at(Namespace::CallbackReference, "ref-1", start)
                    .is_ok()
            );
        }
        assert!(
            limiter
                .check_at(Namespace::CallbackReference, "ref-1", start)
                .is_err()
        );
        // Other callback references, admin login and vote init still work.
        assert!(
            limiter
                .check_at(Namespace::CallbackReference, "ref-2", start)
                .is_ok()
        );
        assert!(
            limiter
                .check_at(Namespace::AdminLogin, "5.6.7.8", start)
                .is_ok()
        );
        assert!(
            limiter
                .check_at(Namespace::VoteInit, "5.6.7.8", start)
                .is_ok()
        );
    }

    #[test]
    fn cleanup_uses_the_namespace_own_window() {
        let limiter = RateLimiter::new();
        let start = Instant::now();
        // Fill an admin-login bucket at t=0 (10 minute window).
        for _ in 0..5 {
            assert!(
                limiter
                    .check_at(Namespace::AdminLogin, "admin-ip", start)
                    .is_ok()
            );
        }
        // A callback call at t=61s has a 60s window; it must not prune the
        // admin-login bucket, which is still inside its 10 minute window.
        let _ = limiter.check_at(
            Namespace::CallbackReference,
            "ref",
            start + Duration::from_secs(61),
        );
        assert!(
            limiter
                .check_at(
                    Namespace::AdminLogin,
                    "admin-ip",
                    start + Duration::from_secs(61)
                )
                .is_err()
        );
    }
}
