//! Operator-managed integration secrets: Paystack API keys and the Google
//! OAuth client used for admin sign-in.
//!
//! Values are encrypted at rest with the deployment's secrets key and are
//! write-only from the console: reads return only whether a value is
//! configured, where it came from and a short non-sensitive hint.

use polls_core::crypto::encrypt_secret;
use polls_core::time::now_unix;
use polls_store::admin::{self, SessionRow};

use crate::error::ServiceError;
use crate::paystack;
use crate::state::{
    App, SECRET_GOOGLE_CLIENT_ID, SECRET_GOOGLE_CLIENT_SECRET, SECRET_PAYSTACK_PUBLIC_KEY,
    SECRET_PAYSTACK_SECRET_KEY, SETTING_GOOGLE_ALLOWED_EMAILS,
};

#[derive(Debug, Clone)]
pub struct SecretStatus {
    pub configured: bool,
    pub source: &'static str,
    pub hint: String,
}

#[derive(Debug, Clone)]
pub struct SecretsView {
    pub paystack_secret: SecretStatus,
    pub paystack_public: SecretStatus,
    pub google_client_id: SecretStatus,
    pub google_client_secret: SecretStatus,
    pub google_allowed_emails: String,
    pub google_redirect_uri: String,
    pub google_configured: bool,
}

fn hint_last4(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let tail: String = chars[chars.len().saturating_sub(4)..].iter().collect();
    format!("••••{tail}")
}

fn key_mode(value: &str) -> &'static str {
    if value.starts_with("sk_live_") || value.starts_with("pk_live_") {
        "live"
    } else if value.starts_with("sk_test_") || value.starts_with("pk_test_") {
        "test"
    } else {
        "unknown"
    }
}

fn status_for(
    stored_hint: Option<&str>,
    env_present: bool,
    env_hint: impl FnOnce() -> String,
) -> SecretStatus {
    if let Some(hint) = stored_hint {
        SecretStatus {
            configured: true,
            source: "console",
            hint: hint.to_owned(),
        }
    } else if env_present {
        SecretStatus {
            configured: true,
            source: "environment",
            hint: env_hint(),
        }
    } else {
        SecretStatus {
            configured: false,
            source: "missing",
            hint: String::new(),
        }
    }
}

/// Parse and normalise a comma/whitespace separated email allowlist.
pub fn parse_allowed_emails(value: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for item in value.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        let item = item.trim().to_ascii_lowercase();
        if item.is_empty() {
            continue;
        }
        let valid = item.len() <= 254
            && item.matches('@').count() == 1
            && !item.starts_with('@')
            && !item.ends_with('@')
            && item.split_once('@').is_some_and(|(_, domain)| {
                domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
            });
        if !valid {
            return Err(format!("“{item}” is not a valid email address"));
        }
        if !out.contains(&item) {
            out.push(item);
        }
    }
    Ok(out)
}

pub async fn secrets_view(app: &App) -> Result<SecretsView, ServiceError> {
    let effective = app.effective_config().await;
    let rows = admin::load_secrets(&app.db).await?;
    let readable = |key: &str| -> Option<String> {
        rows.iter()
            .find(|row| row.key == key)
            .map(|row| (row.hint.clone(), app.decrypt_stored_secret(&row.ciphertext)))
            .filter(|(_, value)| value.is_some())
            .map(|(hint, _)| hint)
    };
    let paystack_secret = status_for(
        readable(SECRET_PAYSTACK_SECRET_KEY).as_deref(),
        app.config.paystack_secret.is_some(),
        || {
            app.config
                .paystack_secret
                .as_deref()
                .map(|key| format!("{} key from environment", key_mode(key)))
                .unwrap_or_default()
        },
    );
    let paystack_public = status_for(
        readable(SECRET_PAYSTACK_PUBLIC_KEY).as_deref(),
        app.config.paystack_public_key.is_some(),
        || "public key from environment".into(),
    );
    let google_client_id = status_for(
        readable(SECRET_GOOGLE_CLIENT_ID).as_deref(),
        app.config.google_client_id.is_some(),
        || "client ID from environment".into(),
    );
    let google_client_secret = status_for(
        readable(SECRET_GOOGLE_CLIENT_SECRET).as_deref(),
        app.config.google_client_secret.is_some(),
        || "client secret from environment".into(),
    );
    let google_allowed_emails = effective.google_allowed_emails.join(", ");
    Ok(SecretsView {
        paystack_secret,
        paystack_public,
        google_client_id,
        google_client_secret,
        google_allowed_emails,
        google_redirect_uri: effective.google_redirect_uri(),
        google_configured: effective.google_login_configured(),
    })
}

fn encryption_key(app: &App) -> Result<&str, ServiceError> {
    app.config
        .secrets_encryption_key
        .as_deref()
        .ok_or_else(|| ServiceError::Config("Secret storage is not configured".into()))
}

/// Validate and save Paystack keys entered in the console. The secret key is
/// checked against Paystack before it is stored, so an invalid key is refused
/// instead of silently breaking checkout later.
pub async fn save_paystack_keys(
    app: &App,
    session: &SessionRow,
    secret_key: &str,
    public_key: &str,
) -> Result<(), ServiceError> {
    let secret_key = secret_key.trim();
    if secret_key.is_empty() {
        return Err(ServiceError::Validation(
            "Enter the Paystack secret key".into(),
        ));
    }
    if secret_key.chars().any(char::is_whitespace) || secret_key.len() < 20 {
        return Err(ServiceError::Validation(
            "That does not look like a Paystack secret key".into(),
        ));
    }
    if !secret_key.starts_with("sk_live_") && !secret_key.starts_with("sk_test_") {
        return Err(ServiceError::Validation(
            "Paystack secret keys start with sk_live_ or sk_test_".into(),
        ));
    }
    let key_material = encryption_key(app)?;
    let effective = app.effective_config().await;
    paystack::verify_key(&app.http, &effective.paystack_api_base, secret_key)
        .await
        .map_err(|error| {
            ServiceError::Validation(format!("Paystack rejected this secret key: {error}"))
        })?;
    let mode = key_mode(secret_key);
    let ciphertext = encrypt_secret(key_material, secret_key)
        .map_err(|error| ServiceError::Internal(format!("could not encrypt secret: {error}")))?;
    let now = now_unix();
    admin::save_secret(
        &app.db,
        SECRET_PAYSTACK_SECRET_KEY,
        &ciphertext,
        &format!("{mode} · {}", hint_last4(secret_key)),
        session.admin_id,
        now,
    )
    .await?;

    let public_key = public_key.trim();
    if !public_key.is_empty() {
        if public_key.chars().any(char::is_whitespace)
            || !(public_key.starts_with("pk_live_") || public_key.starts_with("pk_test_"))
        {
            return Err(ServiceError::Validation(
                "Paystack public keys start with pk_live_ or pk_test_".into(),
            ));
        }
        let ciphertext = encrypt_secret(key_material, public_key).map_err(|error| {
            ServiceError::Internal(format!("could not encrypt secret: {error}"))
        })?;
        admin::save_secret(
            &app.db,
            SECRET_PAYSTACK_PUBLIC_KEY,
            &ciphertext,
            &format!("{} · {}", key_mode(public_key), hint_last4(public_key)),
            session.admin_id,
            now,
        )
        .await?;
    }
    Ok(())
}

/// Remove the console-stored Paystack keys; the environment values (if any)
/// take over again.
pub async fn clear_paystack_keys(app: &App, session: &SessionRow) -> Result<(), ServiceError> {
    let now = now_unix();
    admin::delete_secret(&app.db, SECRET_PAYSTACK_SECRET_KEY, session.admin_id, now).await?;
    admin::delete_secret(&app.db, SECRET_PAYSTACK_PUBLIC_KEY, session.admin_id, now).await?;
    Ok(())
}

/// Save the Google OAuth client and admin email allowlist. A blank client
/// secret keeps the previously stored/environment secret.
pub async fn save_google_config(
    app: &App,
    session: &SessionRow,
    client_id: &str,
    client_secret: &str,
    allowed_emails: &str,
) -> Result<(), ServiceError> {
    let client_id = client_id.trim();
    if client_id.is_empty() || !client_id.ends_with(".apps.googleusercontent.com") {
        return Err(ServiceError::Validation(
            "Google client IDs end with .apps.googleusercontent.com".into(),
        ));
    }
    let emails = parse_allowed_emails(allowed_emails).map_err(ServiceError::Validation)?;
    if emails.is_empty() {
        return Err(ServiceError::Validation(
            "Add at least one Google email address allowed to sign in".into(),
        ));
    }
    let key_material = encryption_key(app)?;
    let now = now_unix();
    let secret = client_secret.trim();
    if !secret.is_empty() {
        if secret.chars().any(char::is_whitespace) || secret.len() < 8 {
            return Err(ServiceError::Validation(
                "That does not look like a Google client secret".into(),
            ));
        }
        let ciphertext = encrypt_secret(key_material, secret).map_err(|error| {
            ServiceError::Internal(format!("could not encrypt secret: {error}"))
        })?;
        admin::save_secret(
            &app.db,
            SECRET_GOOGLE_CLIENT_SECRET,
            &ciphertext,
            &hint_last4(secret),
            session.admin_id,
            now,
        )
        .await?;
    } else {
        let effective = app.effective_config().await;
        let existing = admin::get_secret(&app.db, SECRET_GOOGLE_CLIENT_SECRET)
            .await?
            .is_some_and(|row| app.decrypt_stored_secret(&row.ciphertext).is_some());
        if !existing && effective.google_client_secret.is_none() {
            return Err(ServiceError::Validation(
                "Enter the Google client secret".into(),
            ));
        }
    }
    let ciphertext = encrypt_secret(key_material, client_id)
        .map_err(|error| ServiceError::Internal(format!("could not encrypt secret: {error}")))?;
    admin::save_secret(
        &app.db,
        SECRET_GOOGLE_CLIENT_ID,
        &ciphertext,
        client_id,
        session.admin_id,
        now,
    )
    .await?;
    admin::save_text_setting(
        &app.db,
        SETTING_GOOGLE_ALLOWED_EMAILS,
        &emails.join(", "),
        session.admin_id,
        now,
    )
    .await?;
    Ok(())
}

pub async fn clear_google_config(app: &App, session: &SessionRow) -> Result<(), ServiceError> {
    let now = now_unix();
    admin::delete_secret(&app.db, SECRET_GOOGLE_CLIENT_ID, session.admin_id, now).await?;
    admin::delete_secret(&app.db, SECRET_GOOGLE_CLIENT_SECRET, session.admin_id, now).await?;
    admin::save_text_setting(
        &app.db,
        SETTING_GOOGLE_ALLOWED_EMAILS,
        "",
        session.admin_id,
        now,
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_parsing_normalises_and_rejects_bad_addresses() {
        let list =
            parse_allowed_emails(" Owner@Example.com, ops@example.org\nops@example.org").unwrap();
        assert_eq!(list, vec!["owner@example.com", "ops@example.org"]);
        assert!(parse_allowed_emails("not-an-email").is_err());
        assert!(parse_allowed_emails("a@b").is_err());
        assert!(parse_allowed_emails("a@b.c@d.e").is_err());
        assert!(parse_allowed_emails("").unwrap().is_empty());
    }

    #[test]
    fn hints_never_reveal_the_whole_secret() {
        assert_eq!(hint_last4("sk_live_1234567890abcdef"), "••••cdef");
        assert_eq!(key_mode("sk_live_abc"), "live");
        assert_eq!(key_mode("sk_test_abc"), "test");
        assert_eq!(key_mode("pk_live_abc"), "live");
        assert_eq!(key_mode("nonsense"), "unknown");
    }
}
