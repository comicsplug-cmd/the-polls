use crate::prelude::*;

#[derive(Clone)]
pub(crate) struct Config {
    pub(crate) bind: String,
    pub(crate) database_url: String,
    pub(crate) public_base_url: String,
    pub(crate) api_public_url: String,
    pub(crate) paystack_api_base: String,
    pub(crate) paystack_secret: Option<String>,
    pub(crate) synthetic_domain: String,
    pub(crate) device_hmac_key: Option<String>,
    pub(crate) card_fingerprint_hmac_key: Option<String>,
    /// Separate key for the public ballot code. Falls back to the card key so
    /// existing deployments keep resolving codes; set it to stop using one key
    /// for two purposes.
    pub(crate) vote_code_hmac_key: Option<String>,
    pub(crate) admin_password_hash: Option<String>,
    pub(crate) admin_session_hmac_key: Option<String>,
    pub(crate) admin_username: String,
    /// How many proxies in front of the API we operate. Drives which
    /// `X-Forwarded-For` entry is trusted for rate limiting. See `client_key`.
    pub(crate) trusted_proxy_hops: usize,
    pub(crate) cookie_secure: bool,
    pub(crate) paid_polling_enabled: bool,
    pub(crate) demo_mode: bool,
    /// Ignore the scheduled `open_at` gate while still enforcing `close_at` and
    /// any operator force-close. Intended for an early launch, not for removing
    /// the closing deadline.
    pub(crate) open_polls_now: bool,
    pub(crate) terms_approved: bool,
    pub(crate) fee_pass_through_confirmed: bool,
    pub(crate) legal_review_approved: bool,
    pub(crate) paystack_live_approved: bool,
    pub(crate) roster_verification_approved: bool,
    pub(crate) payment_refund_rehearsals_complete: bool,
    pub(crate) production_domain_configured: bool,
    pub(crate) backups_and_restore_verified: bool,
    pub(crate) refund_reserve_ready: bool,
    pub(crate) admin_controls_verified: bool,
}

/// Boolean switches the admin console may toggle at runtime. Each one starts
/// from its environment default; a row in `admin_settings` overrides it.
/// Secrets, keys and URLs are deliberately absent: those stay in the
/// deployment environment (AWS Secrets Manager) and can never be set, shown
/// or faked from the console, so a toggle alone cannot enable live payments.
pub(crate) const TOGGLE_KEYS: [&str; 13] = [
    "paid_polling_enabled",
    "demo_mode",
    "open_polls_now",
    "fee_pass_through_confirmed",
    "terms_approved",
    "legal_review_approved",
    "paystack_live_approved",
    "roster_verification_approved",
    "payment_refund_rehearsals_complete",
    "production_domain_configured",
    "backups_and_restore_verified",
    "refund_reserve_ready",
    "admin_controls_verified",
];

impl Config {
    pub(crate) fn apply_toggle(&mut self, key: &str, value: bool) -> bool {
        match key {
            "paid_polling_enabled" => self.paid_polling_enabled = value,
            "demo_mode" => self.demo_mode = value,
            "open_polls_now" => self.open_polls_now = value,
            "fee_pass_through_confirmed" => self.fee_pass_through_confirmed = value,
            "terms_approved" => self.terms_approved = value,
            "legal_review_approved" => self.legal_review_approved = value,
            "paystack_live_approved" => self.paystack_live_approved = value,
            "roster_verification_approved" => self.roster_verification_approved = value,
            "payment_refund_rehearsals_complete" => {
                self.payment_refund_rehearsals_complete = value
            }
            "production_domain_configured" => self.production_domain_configured = value,
            "backups_and_restore_verified" => self.backups_and_restore_verified = value,
            "refund_reserve_ready" => self.refund_reserve_ready = value,
            "admin_controls_verified" => self.admin_controls_verified = value,
            _ => return false,
        }
        true
    }

    pub(crate) fn toggle_value(&self, key: &str) -> Option<bool> {
        Some(match key {
            "paid_polling_enabled" => self.paid_polling_enabled,
            "demo_mode" => self.demo_mode,
            "open_polls_now" => self.open_polls_now,
            "fee_pass_through_confirmed" => self.fee_pass_through_confirmed,
            "terms_approved" => self.terms_approved,
            "legal_review_approved" => self.legal_review_approved,
            "paystack_live_approved" => self.paystack_live_approved,
            "roster_verification_approved" => self.roster_verification_approved,
            "payment_refund_rehearsals_complete" => self.payment_refund_rehearsals_complete,
            "production_domain_configured" => self.production_domain_configured,
            "backups_and_restore_verified" => self.backups_and_restore_verified,
            "refund_reserve_ready" => self.refund_reserve_ready,
            "admin_controls_verified" => self.admin_controls_verified,
            _ => return None,
        })
    }

    pub(crate) fn from_env() -> Self {
        let card_fingerprint_hmac_key = nonempty_env("CARD_FINGERPRINT_HMAC_KEY");
        Self {
            bind: env::var("API_BIND").unwrap_or_else(|_| "127.0.0.1:8080".into()),
            database_url: env::var("DATABASE_URL")
                .unwrap_or_else(|_| "sqlite://./server/data/polls.sqlite?mode=rwc".into()),
            public_base_url: env::var("PUBLIC_BASE_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:3000".into()),
            api_public_url: env::var("API_PUBLIC_URL")
                .unwrap_or_else(|_| "http://localhost:8080".into()),
            paystack_api_base: env::var("PAYSTACK_API_BASE")
                .unwrap_or_else(|_| "https://api.paystack.co".into()),
            paystack_secret: nonempty_env("PAYSTACK_SECRET_KEY"),
            synthetic_domain: env::var("PAYSTACK_SYNTHETIC_EMAIL_DOMAIN")
                .unwrap_or_else(|_| "receipts.invalid".into()),
            device_hmac_key: nonempty_env("DEVICE_FINGERPRINT_HMAC_KEY"),
            vote_code_hmac_key: nonempty_env("VOTE_CODE_HMAC_KEY")
                .or_else(|| card_fingerprint_hmac_key.clone()),
            card_fingerprint_hmac_key,
            admin_password_hash: nonempty_env("ADMIN_PASSWORD_HASH"),
            admin_session_hmac_key: nonempty_env("ADMIN_SESSION_HMAC_KEY"),
            admin_username: env::var("ADMIN_USERNAME").unwrap_or_else(|_| "admin".into()),
            trusted_proxy_hops: env_usize("TRUSTED_PROXY_HOPS", 1),
            cookie_secure: env_bool("COOKIE_SECURE", false),
            paid_polling_enabled: env_bool("PAID_POLLING_ENABLED", false),
            demo_mode: env_bool("DEMO_MODE", false),
            open_polls_now: env_bool("OPEN_POLLS_NOW", false),
            terms_approved: env_bool("TERMS_APPROVED", false),
            fee_pass_through_confirmed: env_bool("PAYSTACK_FEE_PASS_THROUGH_CONFIRMED", false),
            legal_review_approved: env_bool("LEGAL_REVIEW_APPROVED", false),
            paystack_live_approved: env_bool("PAYSTACK_LIVE_APPROVED", false),
            roster_verification_approved: env_bool("ROSTER_VERIFICATION_APPROVED", false),
            payment_refund_rehearsals_complete: env_bool(
                "PAYMENT_REFUND_REHEARSALS_COMPLETE",
                false,
            ),
            production_domain_configured: env_bool("PRODUCTION_DOMAIN_CONFIGURED", false),
            backups_and_restore_verified: env_bool("BACKUPS_AND_RESTORE_VERIFIED", false),
            refund_reserve_ready: env_bool("REFUND_RESERVE_READY", false),
            admin_controls_verified: env_bool("ADMIN_CONTROLS_VERIFIED", false),
        }
    }

    pub(crate) fn launch_gates_complete(&self) -> bool {
        self.terms_approved
            && self.legal_review_approved
            && self.paystack_live_approved
            && self.roster_verification_approved
            && self.payment_refund_rehearsals_complete
            && self.production_domain_configured
            && self.backups_and_restore_verified
            && self.refund_reserve_ready
            && self.admin_controls_verified
            && self.paystack_secret.is_some()
            && self.device_hmac_key.is_some()
            && self.card_fingerprint_hmac_key.is_some()
            && self.admin_password_hash.is_some()
            && self.admin_session_hmac_key.is_some()
            && self.cookie_secure
            && self.public_base_url.starts_with("https://")
            && self.api_public_url.starts_with("https://")
            && self
                .paystack_secret
                .as_deref()
                .is_some_and(|key| key.starts_with("sk_live_"))
    }

    /// Whether checkout may start. Live mode needs every launch gate. Demo mode
    /// is a deliberate, test-key-only path so the whole payment → ballot →
    /// receipt loop can be rehearsed without pretending the product is live.
    pub(crate) fn payments_ready(&self) -> bool {
        if !self.paid_polling_enabled || !self.fee_pass_through_confirmed {
            return false;
        }
        if self.paystack_secret.is_none()
            || self.device_hmac_key.is_none()
            || self.card_fingerprint_hmac_key.is_none()
        {
            return false;
        }
        if self.demo_mode {
            return self
                .paystack_secret
                .as_deref()
                .is_some_and(|key| key.starts_with("sk_test_"));
        }
        self.launch_gates_complete()
    }

    pub(crate) fn mode_label(&self) -> &'static str {
        if self.demo_mode { "test" } else { "live" }
    }
}
pub(crate) fn nonempty_env(name: &str) -> Option<String> {
    env::var(name).ok().filter(|v| !v.trim().is_empty())
}
pub(crate) fn env_bool(name: &str, default: bool) -> bool {
    env::var(name)
        .ok()
        .and_then(|v| v.parse::<bool>().ok())
        .unwrap_or(default)
}
pub(crate) fn env_usize(name: &str, default: usize) -> usize {
    env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(default)
}
