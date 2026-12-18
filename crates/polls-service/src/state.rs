use std::sync::Arc;
use std::time::Duration;

use polls_core::config::Config;
use polls_store::StoreError;
use polls_store::admin;
use sqlx::SqlitePool;

use crate::metrics::Metrics;

/// Shared application state for the service layer and the web layer.
pub struct App {
    pub db: SqlitePool,
    pub config: Config,
    pub http: reqwest::Client,
    pub metrics: Arc<Metrics>,
}

impl App {
    pub fn new(db: SqlitePool, config: Config) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .expect("reqwest client with static config");
        Self {
            db,
            config,
            http,
            metrics: Arc::new(Metrics::default()),
        }
    }

    pub fn with_http(db: SqlitePool, config: Config, http: reqwest::Client) -> Self {
        Self {
            db,
            config,
            http,
            metrics: Arc::new(Metrics::default()),
        }
    }

    /// Environment defaults with any console toggles applied on top. Loaded per
    /// request so a toggle takes effect immediately. A settings read failure
    /// falls back to the environment defaults rather than failing public reads;
    /// admin pages query the store directly and surface store faults.
    pub async fn effective_config(&self) -> Config {
        let mut config = self.config.clone();
        match admin::load_settings(&self.db).await {
            Ok(rows) => {
                for (key, value) in rows {
                    if let Ok(enabled) = value.parse::<bool>() {
                        config.apply_toggle(&key, enabled);
                    }
                }
            }
            Err(error) => {
                tracing::warn!(%error, "could not load console settings; using environment defaults")
            }
        }
        if config.admin_password_hash.is_none() {
            let has_admin = admin::count_active_admins(&self.db).await.unwrap_or(0) > 0;
            if has_admin {
                config.admin_password_hash = Some("db-admin-accounts".to_owned());
            }
        }
        config
    }

    pub async fn load_settings_rows(&self) -> Result<Vec<(String, String)>, StoreError> {
        admin::load_settings(&self.db).await
    }
}
