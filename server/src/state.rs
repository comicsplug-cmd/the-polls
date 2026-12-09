use crate::config::Config;
use crate::metrics::Metrics;
use crate::prelude::*;

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) db: SqlitePool,
    pub(crate) http: Client,
    pub(crate) config: Config,
    pub(crate) limits: RateLimits,
    pub(crate) metrics: Arc<Metrics>,
}

/// Small in-process sliding-window limiter. One API process owns the buckets,
/// and restarting the process clears them. That is enough to stop accidental
/// card-testing loops, ballot spam, and admin password guessing without adding
/// Redis to a single-box deployment.
#[derive(Clone, Default)]
pub(crate) struct RateLimits {
    pub(crate) buckets: Arc<Mutex<HashMap<String, Vec<Instant>>>>,
}

impl RateLimits {
    pub(crate) fn allow(&self, key: &str, max: usize, window: Duration) -> bool {
        let now = Instant::now();
        let mut guard = match self.buckets.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if guard.len() > 20_000 {
            guard.retain(|_, hits| {
                hits.retain(|at| now.duration_since(*at) < window);
                !hits.is_empty()
            });
        }
        // A caller rotating arbitrary bucket keys (forged references, many
        // addresses) must not be able to grow this map without bound. Fail
        // closed for new keys at the cap; existing buckets keep working.
        if guard.len() >= 50_000 && !guard.contains_key(key) {
            return false;
        }
        let hits = guard.entry(key.to_owned()).or_default();
        hits.retain(|at| now.duration_since(*at) < window);
        if hits.len() >= max {
            return false;
        }
        hits.push(now);
        true
    }
}
