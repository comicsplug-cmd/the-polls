//! Runtime configuration and launch gates.
//!
//! Every value is parsed once at startup from the process environment (or an
//! injected source in tests). Secrets and URLs never live in the database or
//! the admin console; the console may only toggle the 13 documented switches.

use std::net::SocketAddr;

use url::Url;

use crate::domain::{Channel, NIGERIAN_STATES};

/// Boolean switches the admin console may toggle at runtime. Each starts from
/// its environment default; a row in `admin_settings` overrides it.
pub const TOGGLE_KEYS: [&str; 13] = [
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

pub const DEFAULT_TERMS_VERSION: &str = "2026-12-18";

#[derive(Debug, Clone)]
pub struct Config {
    pub bind: String,
    pub database_url: String,
    pub public_base_url: String,
    pub paystack_api_base: String,
    pub paystack_secret: Option<String>,
    pub paystack_public_key: Option<String>,
    pub synthetic_domain: String,
    pub device_hmac_key: Option<String>,
    pub card_fingerprint_hmac_key: Option<String>,
    /// Separate key for the public ballot code. Falls back to the card key so
    /// existing deployments keep resolving codes.
    pub vote_code_hmac_key: Option<String>,
    pub admin_password_hash: Option<String>,
    pub admin_session_hmac_key: Option<String>,
    pub admin_username: String,
    /// How many proxies in front of the app we operate. Drives which
    /// `X-Forwarded-For` entry is trusted for rate limiting.
    pub trusted_proxy_hops: usize,
    pub cookie_secure: bool,
    pub paid_polling_enabled: bool,
    pub demo_mode: bool,
    pub open_polls_now: bool,
    pub terms_approved: bool,
    pub fee_pass_through_confirmed: bool,
    pub legal_review_approved: bool,
    pub paystack_live_approved: bool,
    pub roster_verification_approved: bool,
    pub payment_refund_rehearsals_complete: bool,
    pub production_domain_configured: bool,
    pub backups_and_restore_verified: bool,
    pub refund_reserve_ready: bool,
    pub admin_controls_verified: bool,
    pub operator_name: String,
    pub support_email: String,
    /// Google OAuth client for admin sign-in. Values set in the admin console
    /// override these environment defaults at request time.
    pub google_client_id: Option<String>,
    pub google_client_secret: Option<String>,
    pub google_allowed_emails: Vec<String>,
    /// Token endpoint base for Google OAuth (overridable for tests).
    pub google_oauth_base: String,
    /// Userinfo endpoint used to verify the signed-in Google account.
    pub google_userinfo_url: String,
    /// Key material used to encrypt secrets stored from the admin console.
    /// Falls back to the admin session key when no dedicated key is set.
    pub secrets_encryption_key: Option<String>,
}

fn env_bool(source: &dyn Fn(&str) -> Option<String>, name: &str, default: bool) -> bool {
    source(name)
        .and_then(|v| v.trim().parse::<bool>().ok())
        .unwrap_or(default)
}

fn env_usize(source: &dyn Fn(&str) -> Option<String>, name: &str, default: usize) -> usize {
    source(name)
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|v| *v >= 1)
        .unwrap_or(default)
}

fn nonempty(source: &dyn Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    source(name)
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

/// Whether a domain can carry the synthetic Paystack receipt address.
/// Paystack rejects addresses on reserved, non-routable TLDs such as
/// `.invalid`, `.local` and `.example` with `"email" must be a valid email`,
/// so those are refused before a checkout is attempted.
pub fn valid_synthetic_domain(value: &str) -> bool {
    let value = value.trim().to_ascii_lowercase();
    if value.is_empty() || value.len() > 253 || value.contains('@') || value.contains(' ') {
        return false;
    }
    let labels: Vec<&str> = value.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let label_ok = |label: &&str| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    if !labels.iter().all(label_ok) {
        return false;
    }
    let tld = *labels.last().unwrap_or(&"");
    let reserved = [
        "invalid",
        "local",
        "localhost",
        "example",
        "test",
        "internal",
    ];
    tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic()) && !reserved.contains(&tld)
}

/// Default synthetic domain: the site's own public host when it is a real
/// domain, otherwise the production domain. Never a reserved TLD.
pub fn default_synthetic_domain(public_base_url: &str) -> String {
    if let Ok(url) = Url::parse(public_base_url)
        && let Some(host) = url.host_str()
    {
        let host = host.to_ascii_lowercase();
        let is_ip = host.parse::<std::net::IpAddr>().is_ok();
        if !is_ip && host != "localhost" && valid_synthetic_domain(&host) {
            return host;
        }
    }
    "thepolls.site".into()
}

fn email_list(value: &str) -> Vec<String> {
    value
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .map(|item| item.trim().to_ascii_lowercase())
        .filter(|item| !item.is_empty())
        .collect()
}

impl Config {
    /// Build a configuration from any key/value source. Missing values take
    /// safe defaults (payments stay locked, cookies are not marked Secure).
    pub fn from_source(source: impl Fn(&str) -> Option<String>) -> Self {
        let card_fingerprint_hmac_key = nonempty(&source, "CARD_FINGERPRINT_HMAC_KEY");
        let vote_code_hmac_key =
            nonempty(&source, "VOTE_CODE_HMAC_KEY").or_else(|| card_fingerprint_hmac_key.clone());
        let public_base_url = source("PUBLIC_BASE_URL")
            .unwrap_or_else(|| "http://127.0.0.1:8080".into())
            .trim()
            .trim_end_matches('/')
            .to_owned();
        let synthetic_domain = nonempty(&source, "PAYSTACK_SYNTHETIC_EMAIL_DOMAIN")
            .filter(|domain| valid_synthetic_domain(domain))
            .unwrap_or_else(|| default_synthetic_domain(&public_base_url));
        let admin_session_hmac_key = nonempty(&source, "ADMIN_SESSION_HMAC_KEY");
        Self {
            bind: source("API_BIND").unwrap_or_else(|| "127.0.0.1:8080".into()),
            database_url: source("DATABASE_URL")
                .unwrap_or_else(|| "sqlite://./data/polls.sqlite?mode=rwc".into()),
            public_base_url,
            paystack_api_base: source("PAYSTACK_API_BASE")
                .unwrap_or_else(|| "https://api.paystack.co".into())
                .trim()
                .trim_end_matches('/')
                .to_owned(),
            paystack_secret: nonempty(&source, "PAYSTACK_SECRET_KEY"),
            paystack_public_key: nonempty(&source, "PAYSTACK_PUBLIC_KEY"),
            synthetic_domain,
            device_hmac_key: nonempty(&source, "DEVICE_FINGERPRINT_HMAC_KEY"),
            vote_code_hmac_key,
            card_fingerprint_hmac_key,
            admin_password_hash: nonempty(&source, "ADMIN_PASSWORD_HASH"),
            admin_session_hmac_key: admin_session_hmac_key.clone(),
            admin_username: source("ADMIN_USERNAME")
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "admin".into()),
            trusted_proxy_hops: env_usize(&source, "TRUSTED_PROXY_HOPS", 1),
            cookie_secure: env_bool(&source, "COOKIE_SECURE", false),
            paid_polling_enabled: env_bool(&source, "PAID_POLLING_ENABLED", false),
            demo_mode: env_bool(&source, "DEMO_MODE", false),
            open_polls_now: env_bool(&source, "OPEN_POLLS_NOW", false),
            terms_approved: env_bool(&source, "TERMS_APPROVED", false),
            fee_pass_through_confirmed: env_bool(
                &source,
                "PAYSTACK_FEE_PASS_THROUGH_CONFIRMED",
                false,
            ),
            legal_review_approved: env_bool(&source, "LEGAL_REVIEW_APPROVED", false),
            paystack_live_approved: env_bool(&source, "PAYSTACK_LIVE_APPROVED", false),
            roster_verification_approved: env_bool(&source, "ROSTER_VERIFICATION_APPROVED", false),
            payment_refund_rehearsals_complete: env_bool(
                &source,
                "PAYMENT_REFUND_REHEARSALS_COMPLETE",
                false,
            ),
            production_domain_configured: env_bool(&source, "PRODUCTION_DOMAIN_CONFIGURED", false),
            backups_and_restore_verified: env_bool(&source, "BACKUPS_AND_RESTORE_VERIFIED", false),
            refund_reserve_ready: env_bool(&source, "REFUND_RESERVE_READY", false),
            admin_controls_verified: env_bool(&source, "ADMIN_CONTROLS_VERIFIED", false),
            operator_name: source("OPERATOR_NAME")
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "The Polls".into()),
            support_email: source("SUPPORT_EMAIL")
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "support@thepolls.site".into()),
            google_client_id: nonempty(&source, "GOOGLE_CLIENT_ID"),
            google_client_secret: nonempty(&source, "GOOGLE_CLIENT_SECRET"),
            google_allowed_emails: source("GOOGLE_ALLOWED_EMAILS")
                .map(|value| email_list(&value))
                .unwrap_or_default(),
            google_oauth_base: source("GOOGLE_OAUTH_BASE")
                .unwrap_or_else(|| "https://oauth2.googleapis.com".into())
                .trim()
                .trim_end_matches('/')
                .to_owned(),
            google_userinfo_url: source("GOOGLE_USERINFO_URL")
                .unwrap_or_else(|| "https://www.googleapis.com/oauth2/v3/userinfo".into()),
            secrets_encryption_key: nonempty(&source, "SECRETS_ENCRYPTION_KEY")
                .or(admin_session_hmac_key),
        }
    }

    /// Google sign-in is offered only when a client id, a client secret and at
    /// least one allowlisted email are configured.
    pub fn google_login_configured(&self) -> bool {
        self.google_client_id.is_some()
            && self.google_client_secret.is_some()
            && !self.google_allowed_emails.is_empty()
    }

    pub fn google_redirect_uri(&self) -> String {
        format!(
            "{}/admin/auth/google/callback",
            self.public_base_url.trim_end_matches('/')
        )
    }

    pub fn google_email_allowed(&self, email: &str) -> bool {
        let email = email.trim().to_ascii_lowercase();
        self.google_allowed_emails.contains(&email)
    }

    /// Set (or clear) the Google allowlist from an operator-supplied string.
    pub fn set_google_allowed_emails(&mut self, value: &str) {
        self.google_allowed_emails = email_list(value);
    }

    pub fn from_env() -> Self {
        Self::from_source(|name| std::env::var(name).ok())
    }

    pub fn apply_toggle(&mut self, key: &str, value: bool) -> bool {
        match key {
            "paid_polling_enabled" => self.paid_polling_enabled = value,
            "demo_mode" => self.demo_mode = value,
            "open_polls_now" => self.open_polls_now = value,
            "fee_pass_through_confirmed" => self.fee_pass_through_confirmed = value,
            "terms_approved" => self.terms_approved = value,
            "legal_review_approved" => self.legal_review_approved = value,
            "paystack_live_approved" => self.paystack_live_approved = value,
            "roster_verification_approved" => self.roster_verification_approved = value,
            "payment_refund_rehearsals_complete" => self.payment_refund_rehearsals_complete = value,
            "production_domain_configured" => self.production_domain_configured = value,
            "backups_and_restore_verified" => self.backups_and_restore_verified = value,
            "refund_reserve_ready" => self.refund_reserve_ready = value,
            "admin_controls_verified" => self.admin_controls_verified = value,
            _ => return false,
        }
        true
    }

    pub fn toggle_value(&self, key: &str) -> Option<bool> {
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

    /// Test-key mode. A live key can never enable demo behaviour, even if the
    /// console toggle is on.
    pub fn demo_active(&self) -> bool {
        self.demo_mode
            && self
                .paystack_secret
                .as_deref()
                .is_some_and(|key| key.starts_with("sk_test_"))
    }

    pub fn paystack_key_mode(&self) -> &'static str {
        match self.paystack_secret.as_deref() {
            Some(key) if key.starts_with("sk_live_") => "live",
            Some(key) if key.starts_with("sk_test_") => "test",
            Some(_) => "unknown",
            None => "missing",
        }
    }

    /// Every attestation plus the secrets and transport settings live checkout
    /// depends on. Console toggles can never invent a secret, an HTTPS origin
    /// or a Secure cookie.
    pub fn launch_gates_complete(&self) -> bool {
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
            && self
                .paystack_secret
                .as_deref()
                .is_some_and(|key| key.starts_with("sk_live_"))
    }

    /// Whether checkout may start. Demo mode is a deliberate test-key-only
    /// path; live mode needs every launch gate.
    pub fn payments_ready(&self) -> bool {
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

    pub fn mode_label(&self) -> &'static str {
        if self.demo_active() { "test" } else { "live" }
    }

    /// Validate values that must be well-formed for the process to start.
    pub fn validate(&self) -> Result<(), ConfigError> {
        self.bind
            .parse::<SocketAddr>()
            .map_err(|e| ConfigError::new(format!("API_BIND must be a socket address: {e}")))?;
        let public = Url::parse(&self.public_base_url)
            .map_err(|e| ConfigError::new(format!("PUBLIC_BASE_URL is not a valid URL: {e}")))?;
        if !matches!(public.scheme(), "http" | "https") || public.host_str().is_none() {
            return Err(ConfigError::new(
                "PUBLIC_BASE_URL must be an absolute http(s) URL",
            ));
        }
        let paystack = Url::parse(&self.paystack_api_base)
            .map_err(|e| ConfigError::new(format!("PAYSTACK_API_BASE is not a valid URL: {e}")))?;
        if !matches!(paystack.scheme(), "http" | "https") {
            return Err(ConfigError::new("PAYSTACK_API_BASE must use http or https"));
        }
        if self.operator_name.trim().is_empty() {
            return Err(ConfigError::new("OPERATOR_NAME must not be empty"));
        }
        if !self.support_email.contains('@') {
            return Err(ConfigError::new("SUPPORT_EMAIL must be an email address"));
        }
        if self.trusted_proxy_hops == 0 {
            return Err(ConfigError::new("TRUSTED_PROXY_HOPS must be at least 1"));
        }
        if !valid_synthetic_domain(&self.synthetic_domain) {
            return Err(ConfigError::new(
                "PAYSTACK_SYNTHETIC_EMAIL_DOMAIN must be a routable domain; reserved TLDs such as .invalid are rejected by Paystack",
            ));
        }
        Ok(())
    }

    /// Non-fatal warnings logged at startup so an operator sees a half-built
    /// production configuration before launch day.
    pub fn warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if self.paystack_key_mode() == "live" && !self.public_base_url.starts_with("https://") {
            warnings.push("live Paystack key configured with a non-HTTPS PUBLIC_BASE_URL".into());
        }
        if self.paystack_key_mode() == "live" && !self.cookie_secure {
            warnings.push("live Paystack key configured with COOKIE_SECURE=false".into());
        }
        if self.demo_active() {
            warnings
                .push("DEMO_MODE is active: Paystack test keys only, no real money moves".into());
        }
        warnings
    }

    pub fn callback_url(&self) -> String {
        format!(
            "{}/api/paystack/callback",
            self.public_base_url.trim_end_matches('/')
        )
    }

    pub fn webhook_url(&self) -> String {
        format!(
            "{}/api/paystack/webhook",
            self.public_base_url.trim_end_matches('/')
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl ConfigError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

/// Countries offered by the ballot form; the server accepts any two uppercase
/// letters but these are the ones the UI presents.
pub const COUNTRIES: &[(&str, &str)] = &[
    ("NG", "Nigeria"),
    ("GH", "Ghana"),
    ("KE", "Kenya"),
    ("ZA", "South Africa"),
    ("GB", "United Kingdom"),
    ("US", "United States"),
];

/// Whether a state code is offered for a country.
pub fn state_codes_for(country: &str) -> &'static [(&'static str, &'static str)] {
    if country == "NG" {
        NIGERIAN_STATES
    } else {
        &[]
    }
}

pub fn parse_channel(value: &str) -> Result<Channel, &'static str> {
    value.parse()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let owned: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |name: &str| {
            owned
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
        }
    }

    #[test]
    fn defaults_keep_payments_locked() {
        let cfg = Config::from_source(map(&[]));
        assert!(!cfg.payments_ready());
        assert!(!cfg.launch_gates_complete());
        assert_eq!(cfg.mode_label(), "live");
        assert!(cfg.validate().is_ok());
        assert_eq!(
            cfg.callback_url(),
            "http://127.0.0.1:8080/api/paystack/callback"
        );
    }

    #[test]
    fn full_live_config_passes_every_gate() {
        let cfg = Config::from_source(map(&[
            ("PUBLIC_BASE_URL", "https://polls.example/"),
            ("PAYSTACK_SECRET_KEY", "sk_live_abc"),
            ("DEVICE_FINGERPRINT_HMAC_KEY", "d"),
            ("CARD_FINGERPRINT_HMAC_KEY", "c"),
            ("ADMIN_PASSWORD_HASH", "h"),
            ("ADMIN_SESSION_HMAC_KEY", "s"),
            ("COOKIE_SECURE", "true"),
            ("PAID_POLLING_ENABLED", "true"),
            ("PAYSTACK_FEE_PASS_THROUGH_CONFIRMED", "true"),
            ("TERMS_APPROVED", "true"),
            ("LEGAL_REVIEW_APPROVED", "true"),
            ("PAYSTACK_LIVE_APPROVED", "true"),
            ("ROSTER_VERIFICATION_APPROVED", "true"),
            ("PAYMENT_REFUND_REHEARSALS_COMPLETE", "true"),
            ("PRODUCTION_DOMAIN_CONFIGURED", "true"),
            ("BACKUPS_AND_RESTORE_VERIFIED", "true"),
            ("REFUND_RESERVE_READY", "true"),
            ("ADMIN_CONTROLS_VERIFIED", "true"),
        ]));
        assert!(cfg.validate().is_ok());
        assert!(cfg.launch_gates_complete());
        assert!(cfg.payments_ready());
        assert_eq!(cfg.public_base_url, "https://polls.example");
        assert_eq!(
            cfg.callback_url(),
            "https://polls.example/api/paystack/callback"
        );
        assert_eq!(cfg.vote_code_hmac_key.as_deref(), Some("c"));
    }

    #[test]
    fn missing_gate_blocks_live_payments() {
        let mut pairs = vec![
            ("PUBLIC_BASE_URL", "https://polls.example"),
            ("PAYSTACK_SECRET_KEY", "sk_live_abc"),
            ("DEVICE_FINGERPRINT_HMAC_KEY", "d"),
            ("CARD_FINGERPRINT_HMAC_KEY", "c"),
            ("ADMIN_PASSWORD_HASH", "h"),
            ("ADMIN_SESSION_HMAC_KEY", "s"),
            ("COOKIE_SECURE", "true"),
            ("PAID_POLLING_ENABLED", "true"),
            ("PAYSTACK_FEE_PASS_THROUGH_CONFIRMED", "true"),
            ("TERMS_APPROVED", "true"),
            ("LEGAL_REVIEW_APPROVED", "true"),
            ("PAYSTACK_LIVE_APPROVED", "true"),
            ("ROSTER_VERIFICATION_APPROVED", "true"),
            ("PAYMENT_REFUND_REHEARSALS_COMPLETE", "true"),
            ("PRODUCTION_DOMAIN_CONFIGURED", "true"),
            ("BACKUPS_AND_RESTORE_VERIFIED", "true"),
            ("REFUND_RESERVE_READY", "true"),
            ("ADMIN_CONTROLS_VERIFIED", "true"),
        ];
        pairs.retain(|(k, _)| *k != "REFUND_RESERVE_READY");
        let cfg = Config::from_source(map(&pairs));
        assert!(!cfg.launch_gates_complete());
        assert!(!cfg.payments_ready());
    }

    #[test]
    fn console_toggles_cannot_fake_a_live_secret() {
        let mut cfg = Config::from_source(map(&[
            ("PAYSTACK_SECRET_KEY", "sk_test_abc"),
            ("DEVICE_FINGERPRINT_HMAC_KEY", "d"),
            ("CARD_FINGERPRINT_HMAC_KEY", "c"),
            ("ADMIN_PASSWORD_HASH", "h"),
            ("ADMIN_SESSION_HMAC_KEY", "s"),
            ("COOKIE_SECURE", "true"),
            ("PUBLIC_BASE_URL", "https://polls.example"),
            ("PAID_POLLING_ENABLED", "true"),
            ("PAYSTACK_FEE_PASS_THROUGH_CONFIRMED", "true"),
        ]));
        for key in TOGGLE_KEYS {
            if key != "demo_mode" {
                assert!(cfg.apply_toggle(key, true));
            }
        }
        assert!(
            !cfg.payments_ready(),
            "a test key must never satisfy live mode"
        );
        assert!(cfg.apply_toggle("demo_mode", true));
        assert!(cfg.demo_mode);
        assert!(cfg.demo_active());
        assert!(
            cfg.payments_ready(),
            "demo mode with a test key can rehearse checkout"
        );
    }

    #[test]
    fn demo_toggle_with_live_key_does_nothing() {
        let mut cfg = Config::from_source(map(&[
            ("PAYSTACK_SECRET_KEY", "sk_live_abc"),
            ("DEVICE_FINGERPRINT_HMAC_KEY", "d"),
            ("CARD_FINGERPRINT_HMAC_KEY", "c"),
        ]));
        cfg.apply_toggle("demo_mode", true);
        assert!(!cfg.demo_active());
    }

    #[test]
    fn rejects_malformed_urls() {
        let cfg = Config::from_source(map(&[("PUBLIC_BASE_URL", "not a url")]));
        assert!(cfg.validate().is_err());
        let cfg = Config::from_source(map(&[("API_BIND", "nope")]));
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn synthetic_email_domain_ignores_reserved_tlds() {
        assert!(!valid_synthetic_domain("receipts.invalid"));
        assert!(!valid_synthetic_domain("polls.local"));
        assert!(!valid_synthetic_domain("polls.example"));
        assert!(!valid_synthetic_domain("localhost"));
        assert!(valid_synthetic_domain("thepolls.site"));
        assert!(valid_synthetic_domain("mail.thepolls.ng"));

        // A deployment still carrying the old `.invalid` value is corrected to
        // the public host instead of failing every checkout at Paystack.
        let cfg = Config::from_source(map(&[
            ("PUBLIC_BASE_URL", "https://thepolls.site"),
            ("PAYSTACK_SYNTHETIC_EMAIL_DOMAIN", "receipts.invalid"),
        ]));
        assert_eq!(cfg.synthetic_domain, "thepolls.site");
        assert!(cfg.validate().is_ok());

        // A real custom domain is honoured.
        let cfg = Config::from_source(map(&[
            ("PUBLIC_BASE_URL", "https://thepolls.site"),
            ("PAYSTACK_SYNTHETIC_EMAIL_DOMAIN", "mail.thepolls.site"),
        ]));
        assert_eq!(cfg.synthetic_domain, "mail.thepolls.site");

        // Local development falls back to the production domain, never localhost.
        let cfg = Config::from_source(map(&[("PUBLIC_BASE_URL", "http://127.0.0.1:8080")]));
        assert_eq!(cfg.synthetic_domain, "thepolls.site");
    }

    #[test]
    fn google_login_needs_client_and_allowlist() {
        let mut cfg = Config::from_source(map(&[
            ("GOOGLE_CLIENT_ID", "abc.apps.googleusercontent.com"),
            ("GOOGLE_CLIENT_SECRET", "secret"),
            (
                "GOOGLE_ALLOWED_EMAILS",
                "Owner@Example.com, ops@example.com",
            ),
        ]));
        assert!(cfg.google_login_configured());
        assert!(cfg.google_email_allowed("owner@example.com"));
        assert!(cfg.google_email_allowed("OPS@example.com"));
        assert!(!cfg.google_email_allowed("stranger@example.com"));
        assert_eq!(
            cfg.google_redirect_uri(),
            "http://127.0.0.1:8080/admin/auth/google/callback"
        );
        cfg.set_google_allowed_emails("");
        assert!(!cfg.google_login_configured());
    }
}
