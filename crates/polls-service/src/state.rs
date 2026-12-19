use std::sync::Arc;
use std::time::Duration;

use polls_core::config::Config;
use polls_core::crypto::decrypt_secret;
use polls_store::StoreError;
use polls_store::admin;
use sqlx::SqlitePool;

use crate::metrics::Metrics;

/// Keys stored (encrypted) in `admin_secrets` by the admin console. Any row
/// overrides the matching environment default at request time.
pub const SECRET_PAYSTACK_SECRET_KEY: &str = "paystack_secret_key";
pub const SECRET_PAYSTACK_PUBLIC_KEY: &str = "paystack_public_key";
pub const SECRET_GOOGLE_CLIENT_ID: &str = "google_client_id";
pub const SECRET_GOOGLE_CLIENT_SECRET: &str = "google_client_secret";
/// Non-secret console setting holding the comma-separated Google allowlist.
pub const SETTING_GOOGLE_ALLOWED_EMAILS: &str = "google_allowed_emails";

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
                    if key == SETTING_GOOGLE_ALLOWED_EMAILS {
                        config.set_google_allowed_emails(&value);
                        continue;
                    }
                    if let Ok(enabled) = value.parse::<bool>() {
                        config.apply_toggle(&key, enabled);
                    }
                }
            }
            Err(error) => {
                tracing::warn!(%error, "could not load console settings; using environment defaults")
            }
        }
        if let Ok(rows) = admin::load_secrets(&self.db).await {
            for row in rows {
                let Some(key_material) = config.secrets_encryption_key.as_deref() else {
                    continue;
                };
                let Some(value) = decrypt_secret(key_material, &row.ciphertext) else {
                    tracing::warn!(secret = %row.key, "stored secret could not be decrypted; keeping environment value");
                    continue;
                };
                match row.key.as_str() {
                    SECRET_PAYSTACK_SECRET_KEY => config.paystack_secret = Some(value),
                    SECRET_PAYSTACK_PUBLIC_KEY => config.paystack_public_key = Some(value),
                    SECRET_GOOGLE_CLIENT_ID => config.google_client_id = Some(value),
                    SECRET_GOOGLE_CLIENT_SECRET => config.google_client_secret = Some(value),
                    _ => {}
                }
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

    /// Decrypt one stored console secret. Used by the secrets management code
    /// to decide whether a console row is readable.
    pub fn decrypt_stored_secret(&self, ciphertext: &str) -> Option<String> {
        let key_material = self.config.secrets_encryption_key.as_deref()?;
        decrypt_secret(key_material, ciphertext)
    }

    pub async fn load_settings_rows(&self) -> Result<Vec<(String, String)>, StoreError> {
        admin::load_settings(&self.db).await
    }
}
