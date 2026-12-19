//! Google OAuth 2.0 authorization-code sign-in for admin accounts.
//!
//! The browser is sent to Google with a one-time, hashed state value; the
//! callback exchanges the code server-side, reads the verified email from
//! Google's userinfo endpoint, checks the admin allowlist, and only then
//! issues the same session cookie as password sign-in. Client credentials come
//! from the admin console (encrypted at rest) or environment defaults.

use polls_core::crypto::{hash_password, random_hex, sha256_hex};
use polls_core::time::now_unix;
use polls_store::admin;
use serde::Deserialize;
use url::Url;

use crate::admin::{self as admin_service, LoginResult};
use crate::error::ServiceError;
use crate::state::App;

const GOOGLE_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const STATE_TTL_SECONDS: i64 = 600;

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UserInfo {
    email: Option<String>,
    #[serde(default)]
    email_verified: Option<serde_json::Value>,
    #[serde(default)]
    name: Option<String>,
}

/// Build the Google authorization URL and persist a one-time state token.
pub async fn start_login(app: &App) -> Result<String, ServiceError> {
    let effective = app.effective_config().await;
    if !effective.google_login_configured() {
        return Err(ServiceError::Config(
            "Google sign-in is not configured yet. Add the client ID, client secret and allowed emails in the console."
                .into(),
        ));
    }
    let client_id = effective
        .google_client_id
        .as_deref()
        .ok_or_else(|| ServiceError::Config("Google client ID is missing".into()))?;
    let state = random_hex::<24>();
    let now = now_unix();
    let state_hash = sha256_hex(&state);
    admin::purge_expired_oauth_states(&app.db, now).await?;
    admin::create_oauth_state(&app.db, &state_hash, now + STATE_TTL_SECONDS, now).await?;

    let mut url = Url::parse(GOOGLE_AUTH_URL)
        .map_err(|e| ServiceError::Internal(format!("invalid Google auth URL: {e}")))?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", &effective.google_redirect_uri())
        .append_pair("response_type", "code")
        .append_pair("scope", "openid email profile")
        .append_pair("state", &state)
        .append_pair("access_type", "online")
        .append_pair("prompt", "select_account");
    Ok(url.into())
}

fn verified(value: Option<&serde_json::Value>) -> bool {
    match value {
        Some(serde_json::Value::Bool(flag)) => *flag,
        Some(serde_json::Value::String(text)) => text.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

/// Complete the Google callback: validate state, exchange the code, read the
/// verified email, enforce the allowlist and issue an admin session. Unknown
/// allowlisted emails get an admin account on first sign-in.
pub async fn finish_login(app: &App, code: &str, state: &str) -> Result<LoginResult, ServiceError> {
    let effective = app.effective_config().await;
    if !effective.google_login_configured() {
        return Err(ServiceError::Config(
            "Google sign-in is not configured".into(),
        ));
    }
    let client_id = effective
        .google_client_id
        .as_deref()
        .ok_or_else(|| ServiceError::Config("Google client ID is missing".into()))?;
    let client_secret = effective
        .google_client_secret
        .as_deref()
        .ok_or_else(|| ServiceError::Config("Google client secret is missing".into()))?;
    let now = now_unix();
    let state_hash = sha256_hex(state.trim());
    if !admin::consume_oauth_state(&app.db, &state_hash, now).await? {
        return Err(ServiceError::Unauthorized(
            "That Google sign-in link expired or was already used. Try again.".into(),
        ));
    }
    let form_body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("code", code)
        .append_pair("client_id", client_id)
        .append_pair("client_secret", client_secret)
        .append_pair("redirect_uri", &effective.google_redirect_uri())
        .append_pair("grant_type", "authorization_code")
        .finish();
    let token_response = app
        .http
        .post(format!(
            "{}/token",
            effective.google_oauth_base.trim_end_matches('/')
        ))
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(form_body)
        .send()
        .await
        .map_err(|_| ServiceError::Internal("Could not reach Google sign-in".into()))?;
    let token_body: TokenResponse = token_response.json().await.map_err(|_| {
        ServiceError::Internal("Google sign-in returned an unreadable response".into())
    })?;
    if let Some(error) = token_body.error {
        tracing::warn!(%error, "Google token exchange failed");
        let detail = token_body
            .error_description
            .unwrap_or_else(|| "Google rejected the sign-in".into());
        return Err(ServiceError::Unauthorized(format!(
            "Google sign-in failed: {detail}"
        )));
    }
    let access_token = token_body
        .access_token
        .filter(|token| !token.is_empty())
        .ok_or_else(|| {
            ServiceError::Unauthorized("Google sign-in did not return an access token".into())
        })?;
    let user_response = app
        .http
        .get(&effective.google_userinfo_url)
        .bearer_auth(&access_token)
        .send()
        .await
        .map_err(|_| ServiceError::Internal("Could not verify the Google account".into()))?;
    if !user_response.status().is_success() {
        return Err(ServiceError::Unauthorized(
            "Google account verification failed".into(),
        ));
    }
    let user: UserInfo = user_response
        .json()
        .await
        .map_err(|_| ServiceError::Internal("Google returned an unreadable account".into()))?;
    let Some(email) = user
        .email
        .as_deref()
        .map(str::trim)
        .filter(|email| !email.is_empty())
        .map(str::to_ascii_lowercase)
    else {
        return Err(ServiceError::Unauthorized(
            "Google did not return an email address".into(),
        ));
    };
    if !verified(user.email_verified.as_ref()) {
        return Err(ServiceError::Unauthorized(
            "That Google account email is not verified".into(),
        ));
    }
    if !effective.google_email_allowed(&email) {
        return Err(ServiceError::Forbidden(
            "That Google account is not on the admin allowlist.".into(),
        ));
    }
    let existing = admin::find_admin_by_username(&app.db, &email).await?;
    let admin_id = match existing {
        Some(creds) if creds.active => creds.id,
        Some(_) => {
            return Err(ServiceError::Forbidden(
                "This admin account is disabled.".into(),
            ));
        }
        None => {
            // A random, never-revealed password keeps the account Google-only
            // until an operator deliberately sets a password.
            let random_secret = random_hex::<32>();
            let hash = hash_password(&random_secret).map_err(|e| {
                ServiceError::Internal(format!("could not prepare admin account: {e}"))
            })?;
            admin::create_admin_from_google(&app.db, &email, &hash, now).await?
        }
    };
    let _ = user.name;
    admin_service::issue_session(app, admin_id).await
}
