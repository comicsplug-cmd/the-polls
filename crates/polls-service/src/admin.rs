//! Admin authentication, sessions, console settings and operator actions.

use std::sync::OnceLock;

use polls_core::config::{DEFAULT_TERMS_VERSION, TOGGLE_KEYS};
use polls_core::crypto::{ct_eq, hash_password, hmac256_hex, random_hex, verify_password};
use polls_core::domain::RosterStatus;
use polls_core::time::now_unix;
use polls_store::admin::{
    self, AdminAccountRow, AdminActiveOutcome, AuditRow, OverviewElectionRow, SessionRow,
};
use polls_store::refunds::PaymentLookup;
use polls_store::{StoreError, ballots};

use crate::error::ServiceError;
use crate::state::App;

const SESSION_HOURS: i64 = 8;

#[derive(Debug, Clone)]
pub struct LoginResult {
    pub token: String,
    pub csrf_token: String,
    pub admin_id: i64,
}

#[derive(Debug, Clone)]
pub struct SettingView {
    pub key: &'static str,
    pub enabled: bool,
    pub source: &'static str,
}

#[derive(Debug, Clone)]
pub struct OverviewView {
    pub mode: &'static str,
    pub demo_mode: bool,
    pub open_polls_now: bool,
    pub paystack_key_mode: &'static str,
    pub payments_ready: bool,
    pub launch_gates_complete: bool,
    pub terms_version: &'static str,
    pub settings: Vec<SettingView>,
    pub elections: Vec<OverviewElectionRow>,
    pub current_admin_id: i64,
    pub operator_name: String,
    pub support_email: String,
}

fn dummy_hash() -> &'static str {
    static DUMMY: OnceLock<String> = OnceLock::new();
    DUMMY.get_or_init(|| hash_password("dummy-password-for-timing-only").unwrap_or_default())
}

fn session_key(app: &App) -> Result<&str, ServiceError> {
    app.config
        .admin_session_hmac_key
        .as_deref()
        .ok_or_else(|| ServiceError::Config("Admin sessions are not configured".into()))
}

/// Verify credentials and create a session. Always performs one Argon2
/// verification, even for an unknown or disabled username, so timing does not
/// reveal whether an account exists.
pub async fn login(app: &App, username: &str, password: &str) -> Result<LoginResult, ServiceError> {
    let username = username.trim();
    let account = admin::find_admin_by_username(&app.db, username).await?;
    let verified = match &account {
        Some(creds) => verify_password(password, &creds.password_hash),
        None => {
            // Run the same work against a real hash to avoid an oracle.
            let hash = app
                .config
                .admin_password_hash
                .as_deref()
                .unwrap_or_else(|| dummy_hash());
            let _ = verify_password(password, hash);
            false
        }
    };
    let Some(creds) = account.filter(|creds| creds.active && verified) else {
        return Err(ServiceError::Unauthorized("Invalid credentials".into()));
    };

    issue_session(app, creds.id).await
}

/// Create a live admin session for an already-authenticated account. Shared by
/// password sign-in and Google sign-in.
pub(crate) async fn issue_session(app: &App, admin_id: i64) -> Result<LoginResult, ServiceError> {
    let key = session_key(app)?;
    let now = now_unix();
    let token = random_hex::<32>();
    // The CSRF token is derived from the session token with the server key, so
    // the server can re-render it into forms on every page load without
    // storing the raw value. It changes only when the session changes.
    let csrf_token = hmac256_hex(key, &format!("csrf:{token}"));
    let token_hash = hmac256_hex(key, &token);
    let csrf_hash = hmac256_hex(key, &csrf_token);
    let expires_at = now + SESSION_HOURS * 3_600;
    admin::create_session(&app.db, &token_hash, admin_id, &csrf_hash, expires_at, now).await?;
    if let Err(error) = admin::touch_last_login(&app.db, admin_id, now).await {
        tracing::warn!(%error, "could not update last login time");
    }
    Ok(LoginResult {
        token,
        csrf_token,
        admin_id,
    })
}

pub async fn logout(app: &App, token: &str) -> Result<(), ServiceError> {
    let key = session_key(app)?;
    let token_hash = hmac256_hex(key, token);
    admin::delete_session(&app.db, &token_hash).await?;
    Ok(())
}

/// Resolve a session cookie to an active admin session.
pub async fn authenticate(
    app: &App,
    token: &str,
    csrf_token: Option<&str>,
    require_csrf: bool,
) -> Result<SessionRow, ServiceError> {
    let key = session_key(app)?;
    let token_hash = hmac256_hex(key, token);
    let now = now_unix();
    let session = admin::find_session(&app.db, &token_hash, now)
        .await?
        .ok_or_else(|| ServiceError::Unauthorized("Admin session required".into()))?;
    if require_csrf {
        let csrf =
            csrf_token.ok_or_else(|| ServiceError::Forbidden("Missing CSRF token".into()))?;
        let expected = hmac256_hex(key, csrf);
        if !ct_eq(session.csrf_hash.as_bytes(), expected.as_bytes()) {
            return Err(ServiceError::Forbidden("Invalid CSRF token".into()));
        }
    }
    Ok(session)
}

/// Validate the CSRF token of an already-resolved session without re-reading it.
pub fn verify_csrf(
    app: &App,
    session: &SessionRow,
    csrf_token: Option<&str>,
) -> Result<(), ServiceError> {
    let key = session_key(app)?;
    let csrf = csrf_token.ok_or_else(|| ServiceError::Forbidden("Missing CSRF token".into()))?;
    let expected = hmac256_hex(key, csrf);
    if !ct_eq(session.csrf_hash.as_bytes(), expected.as_bytes()) {
        return Err(ServiceError::Forbidden("Invalid CSRF token".into()));
    }
    Ok(())
}

pub async fn settings_snapshot(app: &App) -> Result<Vec<SettingView>, ServiceError> {
    let effective = app.effective_config().await;
    let overridden = app.load_settings_rows().await?;
    let keys: Vec<String> = overridden.into_iter().map(|(k, _)| k).collect();
    Ok(TOGGLE_KEYS
        .iter()
        .map(|key| SettingView {
            key,
            enabled: effective.toggle_value(key).unwrap_or(false),
            source: if keys.iter().any(|k| k == key) {
                "console"
            } else {
                "environment"
            },
        })
        .collect())
}

pub async fn set_setting(
    app: &App,
    session: &SessionRow,
    key: &str,
    enabled: bool,
) -> Result<(), ServiceError> {
    if !TOGGLE_KEYS.contains(&key) {
        return Err(ServiceError::Validation("Unknown setting".into()));
    }
    if key == "demo_mode" && enabled && app.effective_config().await.paystack_key_mode() == "live" {
        return Err(ServiceError::Validation(
            "Test mode requires a Paystack test key; it cannot be enabled with a live key".into(),
        ));
    }
    admin::save_setting(&app.db, key, enabled, session.admin_id, now_unix()).await?;
    Ok(())
}

pub async fn overview(app: &App, session: &SessionRow) -> Result<OverviewView, ServiceError> {
    let effective = app.effective_config().await;
    let settings = settings_snapshot(app).await?;
    let elections = admin::overview_elections(&app.db).await?;
    Ok(OverviewView {
        mode: effective.mode_label(),
        demo_mode: effective.demo_active(),
        open_polls_now: effective.open_polls_now,
        paystack_key_mode: effective.paystack_key_mode(),
        payments_ready: effective.payments_ready(),
        launch_gates_complete: effective.launch_gates_complete(),
        terms_version: DEFAULT_TERMS_VERSION,
        settings,
        elections,
        current_admin_id: session.admin_id,
        operator_name: effective.operator_name.clone(),
        support_email: effective.support_email.clone(),
    })
}

/// Change the signed-in admin's password. The current password must verify,
/// the new one must be 16-256 characters and different, and every other live
/// session for the account is signed out.
pub async fn change_password(
    app: &App,
    session: &SessionRow,
    current_token: &str,
    current_password: &str,
    new_password: &str,
) -> Result<(), ServiceError> {
    let key = session_key(app)?;
    let current_hash = admin::find_admin_password_hash(&app.db, session.admin_id)
        .await?
        .ok_or_else(|| ServiceError::NotFound("Admin account not found".into()))?;
    if !verify_password(current_password, &current_hash) {
        return Err(ServiceError::Validation(
            "Current password is incorrect.".into(),
        ));
    }
    let new_chars = new_password.chars().count();
    if new_chars < 16 {
        return Err(ServiceError::Validation(
            "New password must be at least 16 characters".into(),
        ));
    }
    if new_chars > 256 {
        return Err(ServiceError::Validation("New password is too long".into()));
    }
    if new_password == current_password {
        return Err(ServiceError::Validation(
            "New password must be different from the current password".into(),
        ));
    }
    let hash = hash_password(new_password)
        .map_err(|e| ServiceError::Internal(format!("could not hash password: {e}")))?;
    let keep_token_hash = hmac256_hex(key, current_token);
    admin::change_admin_password(
        &app.db,
        session.admin_id,
        &session.username,
        &hash,
        &keep_token_hash,
        now_unix(),
    )
    .await?;
    Ok(())
}

pub async fn list_accounts(app: &App) -> Result<Vec<AdminAccountRow>, ServiceError> {
    Ok(admin::list_admins(&app.db).await?)
}

pub async fn create_account(
    app: &App,
    session: &SessionRow,
    username: &str,
    password: &str,
) -> Result<i64, ServiceError> {
    let username = username.trim();
    let valid_username = (3..=64).contains(&username.chars().count())
        && username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !valid_username {
        return Err(ServiceError::Validation(
            "Username must be 3-64 characters using letters, numbers, dots, underscores or hyphens"
                .into(),
        ));
    }
    let password_chars = password.chars().count();
    if password_chars < 16 {
        return Err(ServiceError::Validation(
            "Password must be at least 16 characters".into(),
        ));
    }
    if password_chars > 256 {
        return Err(ServiceError::Validation("Password is too long".into()));
    }
    let hash = hash_password(password)
        .map_err(|e| ServiceError::Internal(format!("could not hash password: {e}")))?;
    admin::create_admin(&app.db, username, &hash, session.admin_id, now_unix())
        .await
        .map_err(|error| match error {
            StoreError::Conflict(message) => ServiceError::Conflict(message.into()),
            other => ServiceError::Store(other),
        })
}

pub async fn set_account_active(
    app: &App,
    session: &SessionRow,
    target_id: i64,
    active: bool,
) -> Result<(), ServiceError> {
    match admin::set_admin_active(&app.db, target_id, active, session.admin_id, now_unix()).await? {
        AdminActiveOutcome::Updated => Ok(()),
        AdminActiveOutcome::NotFound => {
            Err(ServiceError::NotFound("Admin account not found".into()))
        }
        AdminActiveOutcome::SelfDisable => Err(ServiceError::Conflict(
            "You cannot disable your own account while signed in. Another admin must do it.".into(),
        )),
        AdminActiveOutcome::LastActive => Err(ServiceError::Conflict(
            "The last active admin cannot be disabled".into(),
        )),
    }
}

pub async fn set_roster(
    app: &App,
    session: &SessionRow,
    slug: &str,
    status: RosterStatus,
) -> Result<(), ServiceError> {
    if admin::set_roster_status(&app.db, slug, status, session.admin_id, now_unix()).await? {
        Ok(())
    } else {
        Err(ServiceError::NotFound("Poll not found".into()))
    }
}

pub async fn force_close(app: &App, session: &SessionRow, slug: &str) -> Result<(), ServiceError> {
    if admin::force_close(&app.db, slug, session.admin_id, now_unix()).await? {
        Ok(())
    } else {
        Err(ServiceError::Conflict(
            "Poll not found or already closed".into(),
        ))
    }
}

pub async fn reopen(app: &App, session: &SessionRow, slug: &str) -> Result<(), ServiceError> {
    if admin::reopen_election(&app.db, slug, session.admin_id, now_unix()).await? {
        Ok(())
    } else {
        Err(ServiceError::Conflict(
            "Poll not found or not force-closed".into(),
        ))
    }
}

pub async fn lookup_payment(
    app: &App,
    session: &SessionRow,
    reference: &str,
) -> Result<Option<PaymentLookup>, ServiceError> {
    let reference = reference.trim();
    if reference.is_empty() {
        return Err(ServiceError::Validation("Enter a payment reference".into()));
    }
    let row = polls_store::refunds::lookup_payment(&app.db, reference).await?;
    if row.is_some() {
        admin::insert_audit(
            &app.db,
            session.admin_id,
            "payment_lookup",
            reference,
            serde_json::json!({}),
            now_unix(),
        )
        .await?;
    }
    Ok(row)
}

pub async fn audit_page(
    app: &App,
    page: i64,
    per_page: i64,
) -> Result<(Vec<AuditRow>, i64), ServiceError> {
    let total = admin::count_audit(&app.db).await?;
    let page = page.max(1);
    let rows = admin::list_audit(&app.db, per_page, (page - 1) * per_page).await?;
    Ok((rows, total))
}

/// Resolve a ballot by receipt for admin refund actions.
pub async fn ballot_for_receipt(
    app: &App,
    receipt_id: &str,
) -> Result<(i64, polls_core::domain::BallotStatus), ServiceError> {
    ballots::get_ballot_by_receipt(&app.db, receipt_id)
        .await?
        .ok_or_else(|| ServiceError::NotFound("Receipt not found".into()))
}

/// Recompute the CSRF token for a live session token so server-rendered forms
/// can embed it without storing the raw value.
pub fn csrf_token_for(app: &App, token: &str) -> Result<String, ServiceError> {
    let key = session_key(app)?;
    Ok(hmac256_hex(key, &format!("csrf:{token}")))
}

/// Bulk roster sign-off for one race family. `kind` is the console filter key
/// (president, governor, senate, house, assembly, or all).
pub async fn set_roster_bulk(
    app: &App,
    session: &SessionRow,
    kind: &str,
    status: RosterStatus,
) -> Result<u64, ServiceError> {
    let pattern: Option<&str> = match kind {
        "all" => None,
        "president" => Some("president%"),
        "governor" => Some("%-governor-%"),
        "senate" => Some("senate-%"),
        "house" => Some("house-%"),
        "assembly" => Some("assembly-%"),
        _ => return Err(ServiceError::Validation("Unknown race family".into())),
    };
    Ok(admin::set_roster_bulk(&app.db, status, pattern, session.admin_id, now_unix()).await?)
}
