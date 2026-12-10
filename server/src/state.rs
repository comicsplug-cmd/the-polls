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

impl AppState {
    /// The configuration requests should obey: environment defaults with any
    /// console toggles from `admin_settings` applied on top. Loaded per
    /// request (the table is tiny) so a toggle takes effect immediately and
    /// there is no cache to invalidate. A store failure falls back to the
    /// environment values rather than failing public reads.
    pub(crate) async fn effective_config(&self) -> Config {
        let mut config = self.config.clone();
        if let Ok(rows) = sqlx::query_as::<_, (String, String)>(
            "SELECT key,value FROM admin_settings",
        )
        .fetch_all(&self.db)
        .await
        {
            for (key, value) in rows {
                if let Ok(enabled) = value.parse::<bool>() {
                    config.apply_toggle(&key, enabled);
                }
            }
        }
        // Launch gates ask whether an admin credential exists. Accounts
        // created in the console satisfy that without the environment
        // bootstrap hash, so presence — never the value — is marked here.
        // The sentinel is never used to verify a password; login reads the
        // account's own hash from the database.
        if config.admin_password_hash.is_none() {
            let has_admin = sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM admins WHERE active=1",
            )
            .fetch_one(&self.db)
            .await
            .unwrap_or(0)
            > 0;
            if has_admin {
                config.admin_password_hash = Some("db-admin-accounts".to_string());
            }
        }
        config
    }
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
