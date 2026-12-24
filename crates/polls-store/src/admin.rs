use polls_core::domain::RosterStatus;
use serde_json::json;
use sqlx::{FromRow, SqlitePool};

use crate::error::StoreError;

pub async fn load_settings(pool: &SqlitePool) -> Result<Vec<(String, String)>, StoreError> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, value FROM admin_settings")
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

pub async fn save_setting(
    pool: &SqlitePool,
    key: &str,
    enabled: bool,
    actor_id: i64,
    now: i64,
) -> Result<(), StoreError> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO admin_settings(key,value,updated_by,updated_at) VALUES(?,?,?,?) \
         ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_by=excluded.updated_by, updated_at=excluded.updated_at",
    )
    .bind(key)
    .bind(if enabled { "true" } else { "false" })
    .bind(actor_id)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    insert_audit_tx(
        &mut tx,
        actor_id,
        "setting_changed",
        key,
        &json!({ "enabled": enabled }),
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn insert_audit(
    pool: &SqlitePool,
    actor_id: i64,
    action: &str,
    target: &str,
    detail: serde_json::Value,
    now: i64,
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO admin_audit(admin_id,action,target,created_at,detail) VALUES(?,?,?,?,?)",
    )
    .bind(actor_id)
    .bind(action)
    .bind(target)
    .bind(now)
    .bind(detail.to_string())
    .execute(pool)
    .await?;
    Ok(())
}

async fn insert_audit_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    actor_id: i64,
    action: &str,
    target: &str,
    detail: &serde_json::Value,
    now: i64,
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO admin_audit(admin_id,action,target,created_at,detail) VALUES(?,?,?,?,?)",
    )
    .bind(actor_id)
    .bind(action)
    .bind(target)
    .bind(now)
    .bind(detail.to_string())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, FromRow)]
pub struct AuditRow {
    pub id: i64,
    pub username: String,
    pub action: String,
    pub target: String,
    pub created_at: i64,
    pub detail: String,
}

pub async fn list_audit(
    pool: &SqlitePool,
    limit: i64,
    offset: i64,
) -> Result<Vec<AuditRow>, StoreError> {
    let rows = sqlx::query_as::<_, AuditRow>(
        "SELECT a.id, COALESCE(adm.username, 'admin #' || a.admin_id) AS username, a.action, a.target, a.created_at, a.detail \
         FROM admin_audit a LEFT JOIN admins adm ON adm.id=a.admin_id \
         ORDER BY a.created_at DESC, a.id DESC LIMIT ? OFFSET ?",
    )
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn count_audit(pool: &SqlitePool) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM admin_audit")
        .fetch_one(pool)
        .await?)
}

pub struct AdminCredentials {
    pub id: i64,
    pub password_hash: String,
    pub active: bool,
}

pub async fn find_admin_by_username(
    pool: &SqlitePool,
    username: &str,
) -> Result<Option<AdminCredentials>, StoreError> {
    let row: Option<(i64, String, i64)> =
        sqlx::query_as("SELECT id, password_hash, active FROM admins WHERE username=?")
            .bind(username)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|(id, password_hash, active)| AdminCredentials {
        id,
        password_hash,
        active: active != 0,
    }))
}

pub async fn find_admin_password_hash(
    pool: &SqlitePool,
    admin_id: i64,
) -> Result<Option<String>, StoreError> {
    Ok(
        sqlx::query_scalar("SELECT password_hash FROM admins WHERE id=? AND active=1")
            .bind(admin_id)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn change_admin_password(
    pool: &SqlitePool,
    admin_id: i64,
    username: &str,
    new_hash: &str,
    keep_token_hash: &str,
    now: i64,
) -> Result<(), StoreError> {
    let mut tx = pool.begin().await?;
    let updated = sqlx::query("UPDATE admins SET password_hash=? WHERE id=? AND active=1")
        .bind(new_hash)
        .bind(admin_id)
        .execute(&mut *tx)
        .await?;
    if updated.rows_affected() == 0 {
        return Err(StoreError::NotFound("Admin account not found"));
    }
    sqlx::query("DELETE FROM admin_sessions WHERE admin_id=? AND token_hash<>?")
        .bind(admin_id)
        .bind(keep_token_hash)
        .execute(&mut *tx)
        .await?;
    insert_audit_tx(
        &mut tx,
        admin_id,
        "password_changed",
        username,
        &json!({}),
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn count_active_admins(pool: &SqlitePool) -> Result<i64, StoreError> {
    Ok(
        sqlx::query_scalar("SELECT COUNT(*) FROM admins WHERE active=1")
            .fetch_one(pool)
            .await?,
    )
}

pub async fn create_session(
    pool: &SqlitePool,
    token_hash: &str,
    admin_id: i64,
    csrf_hash: &str,
    expires_at: i64,
    now: i64,
) -> Result<(), StoreError> {
    sqlx::query("INSERT INTO admin_sessions(token_hash,admin_id,csrf_hash,expires_at,created_at) VALUES(?,?,?,?,?)")
        .bind(token_hash)
        .bind(admin_id)
        .bind(csrf_hash)
        .bind(expires_at)
        .bind(now)
        .execute(pool)
        .await?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct SessionRow {
    pub admin_id: i64,
    pub username: String,
    pub csrf_hash: String,
}

pub async fn find_session(
    pool: &SqlitePool,
    token_hash: &str,
    now: i64,
) -> Result<Option<SessionRow>, StoreError> {
    let row: Option<(i64, String, String)> = sqlx::query_as(
        "SELECT s.admin_id, a.username, s.csrf_hash FROM admin_sessions s JOIN admins a ON a.id=s.admin_id \
         WHERE s.token_hash=? AND s.expires_at > ? AND a.active=1",
    )
    .bind(token_hash)
    .bind(now)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(admin_id, username, csrf_hash)| SessionRow {
        admin_id,
        username,
        csrf_hash,
    }))
}

pub async fn delete_session(pool: &SqlitePool, token_hash: &str) -> Result<(), StoreError> {
    sqlx::query("DELETE FROM admin_sessions WHERE token_hash=?")
        .bind(token_hash)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn touch_last_login(
    pool: &SqlitePool,
    admin_id: i64,
    now: i64,
) -> Result<(), StoreError> {
    sqlx::query("UPDATE admins SET last_login_at=? WHERE id=?")
        .bind(now)
        .bind(admin_id)
        .execute(pool)
        .await?;
    Ok(())
}

#[derive(Debug, Clone, FromRow)]
pub struct AdminAccountRow {
    pub id: i64,
    pub username: String,
    pub active: i64,
    pub created_at: i64,
    pub last_login_at: Option<i64>,
}

pub async fn list_admins(pool: &SqlitePool) -> Result<Vec<AdminAccountRow>, StoreError> {
    let rows = sqlx::query_as::<_, AdminAccountRow>(
        "SELECT id, username, active, created_at, last_login_at FROM admins ORDER BY username",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn create_admin(
    pool: &SqlitePool,
    username: &str,
    password_hash: &str,
    actor_id: i64,
    now: i64,
) -> Result<i64, StoreError> {
    let mut tx = pool.begin().await?;
    let id = sqlx::query_scalar::<_, i64>(
        "INSERT INTO admins(username,password_hash,active,created_at) VALUES(?,?,1,?) RETURNING id",
    )
    .bind(username)
    .bind(password_hash)
    .bind(now)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| {
        if e.to_string().contains("UNIQUE") {
            StoreError::Conflict("That username is already taken")
        } else {
            StoreError::Database(e)
        }
    })?;
    insert_audit_tx(
        &mut tx,
        actor_id,
        "admin_created",
        username,
        &json!({}),
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminActiveOutcome {
    Updated,
    NotFound,
    SelfDisable,
    LastActive,
}

pub async fn set_admin_active(
    pool: &SqlitePool,
    target_id: i64,
    active: bool,
    actor_id: i64,
    now: i64,
) -> Result<AdminActiveOutcome, StoreError> {
    let mut tx = pool.begin().await?;
    let target: Option<(String, i64)> =
        sqlx::query_as("SELECT username, active FROM admins WHERE id=?")
            .bind(target_id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((username, _)) = target else {
        return Ok(AdminActiveOutcome::NotFound);
    };
    if !active && target_id == actor_id {
        return Ok(AdminActiveOutcome::SelfDisable);
    }
    if !active {
        let active_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admins WHERE active=1")
            .fetch_one(&mut *tx)
            .await?;
        if active_count <= 1 {
            return Ok(AdminActiveOutcome::LastActive);
        }
    }
    sqlx::query("UPDATE admins SET active=? WHERE id=?")
        .bind(i64::from(active))
        .bind(target_id)
        .execute(&mut *tx)
        .await?;
    let action = if active {
        "admin_activated"
    } else {
        "admin_deactivated"
    };
    insert_audit_tx(&mut tx, actor_id, action, &username, &json!({}), now).await?;
    tx.commit().await?;
    Ok(AdminActiveOutcome::Updated)
}

pub async fn set_roster_status(
    pool: &SqlitePool,
    slug: &str,
    status: RosterStatus,
    actor_id: i64,
    now: i64,
) -> Result<bool, StoreError> {
    let mut tx = pool.begin().await?;
    let updated = sqlx::query("UPDATE elections SET roster_status=? WHERE slug=?")
        .bind(status.as_str())
        .bind(slug)
        .execute(&mut *tx)
        .await?;
    if updated.rows_affected() == 0 {
        return Ok(false);
    }
    insert_audit_tx(
        &mut tx,
        actor_id,
        "roster_status_changed",
        slug,
        &json!({ "roster_status": status.as_str() }),
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn force_close(
    pool: &SqlitePool,
    slug: &str,
    actor_id: i64,
    now: i64,
) -> Result<bool, StoreError> {
    let mut tx = pool.begin().await?;
    let updated = sqlx::query(
        "UPDATE elections SET force_closed_at=? WHERE slug=? AND force_closed_at IS NULL",
    )
    .bind(now)
    .bind(slug)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Ok(false);
    }
    insert_audit_tx(&mut tx, actor_id, "force_close", slug, &json!({}), now).await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn reopen_election(
    pool: &SqlitePool,
    slug: &str,
    actor_id: i64,
    now: i64,
) -> Result<bool, StoreError> {
    let mut tx = pool.begin().await?;
    let updated = sqlx::query(
        "UPDATE elections SET force_closed_at=NULL WHERE slug=? AND force_closed_at IS NOT NULL",
    )
    .bind(slug)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Ok(false);
    }
    insert_audit_tx(&mut tx, actor_id, "reopen_election", slug, &json!({}), now).await?;
    tx.commit().await?;
    Ok(true)
}

#[derive(Debug, Clone, FromRow)]
pub struct OverviewElectionRow {
    pub slug: String,
    pub title: String,
    pub open_at: i64,
    pub close_at: i64,
    pub included: i64,
    pub roster_status: String,
    pub force_closed_at: Option<i64>,
    pub counted: i64,
    pub awaiting_payment: i64,
    pub refunds: i64,
}

#[derive(Debug, Clone, FromRow)]
pub struct RevenueSummaryRow {
    pub counted: i64,
    pub awaiting_payment: i64,
    pub abandoned: i64,
    pub refunded_ballots: i64,
    pub gross_paid_kobo: i64,
    pub refunded_kobo: i64,
    pub fee_kobo: i64,
}

pub async fn revenue_summary(pool: &SqlitePool) -> Result<RevenueSummaryRow, StoreError> {
    Ok(sqlx::query_as::<_, RevenueSummaryRow>(
        "SELECT \
            (SELECT COUNT(*) FROM ballots WHERE status='counted') AS counted, \
            (SELECT COUNT(*) FROM ballots WHERE status IN ('pending','verifying')) AS awaiting_payment, \
            (SELECT COUNT(*) FROM ballots WHERE status='abandoned') AS abandoned, \
            (SELECT COUNT(*) FROM ballots WHERE status IN ('refund_pending','refunding','refunded','refund_failed')) AS refunded_ballots, \
            COALESCE((SELECT SUM(actual_amount_kobo) FROM payments WHERE paid_at IS NOT NULL), 0) AS gross_paid_kobo, \
            COALESCE((SELECT SUM(refund_amount_kobo) FROM payments WHERE refund_status='processed'), 0) AS refunded_kobo, \
            COALESCE((SELECT SUM(fee_kobo) FROM payments WHERE paid_at IS NOT NULL), 0) AS fee_kobo",
    )
    .fetch_one(pool)
    .await?)
}

pub async fn overview_elections(pool: &SqlitePool) -> Result<Vec<OverviewElectionRow>, StoreError> {
    let rows = sqlx::query_as::<_, OverviewElectionRow>(
        "SELECT e.slug, e.title, e.open_at, e.close_at, e.included, e.roster_status, e.force_closed_at, \
            (SELECT COUNT(*) FROM ballots b WHERE b.election_id=e.id AND b.status='counted') AS counted, \
            (SELECT COUNT(*) FROM ballots b WHERE b.election_id=e.id AND b.status IN ('pending','verifying')) AS awaiting_payment, \
            (SELECT COUNT(*) FROM ballots b WHERE b.election_id=e.id AND b.status IN ('refund_pending','refunding','refund_failed')) AS refunds \
         FROM elections e ORDER BY e.election_date, e.title",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

#[derive(Debug, Clone)]
pub struct RiskSignalRow {
    pub poll: String,
    pub repeated_device_groups: i64,
    pub ballots_with_repeats: i64,
}

pub async fn risk_signals(pool: &SqlitePool) -> Result<Vec<RiskSignalRow>, StoreError> {
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT e.title, COUNT(DISTINCT b.device_fingerprint), COUNT(b.id) \
         FROM ballots b JOIN elections e ON e.id=b.election_id \
         WHERE b.device_fingerprint IS NOT NULL AND EXISTS ( \
           SELECT 1 FROM ballots other WHERE other.election_id=b.election_id \
             AND other.device_fingerprint=b.device_fingerprint AND other.id<>b.id) \
         GROUP BY e.id ORDER BY e.title",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(poll, repeated_device_groups, ballots_with_repeats)| RiskSignalRow {
                poll,
                repeated_device_groups,
                ballots_with_repeats,
            },
        )
        .collect())
}

#[derive(Debug, Clone, FromRow)]
pub struct SecretRow {
    pub key: String,
    pub ciphertext: String,
    pub hint: String,
    pub updated_at: i64,
}

pub async fn load_secrets(pool: &SqlitePool) -> Result<Vec<SecretRow>, StoreError> {
    let rows = sqlx::query_as::<_, SecretRow>(
        "SELECT key, ciphertext, hint, updated_at FROM admin_secrets ORDER BY key",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn get_secret(pool: &SqlitePool, key: &str) -> Result<Option<SecretRow>, StoreError> {
    let row = sqlx::query_as::<_, SecretRow>(
        "SELECT key, ciphertext, hint, updated_at FROM admin_secrets WHERE key=?",
    )
    .bind(key)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn save_secret(
    pool: &SqlitePool,
    key: &str,
    ciphertext: &str,
    hint: &str,
    actor_id: i64,
    now: i64,
) -> Result<(), StoreError> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO admin_secrets(key,ciphertext,hint,updated_by,updated_at) VALUES(?,?,?,?,?) \
         ON CONFLICT(key) DO UPDATE SET ciphertext=excluded.ciphertext, hint=excluded.hint, \
           updated_by=excluded.updated_by, updated_at=excluded.updated_at",
    )
    .bind(key)
    .bind(ciphertext)
    .bind(hint)
    .bind(actor_id)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    insert_audit_tx(
        &mut tx,
        actor_id,
        "secret_updated",
        key,
        &json!({ "hint": hint }),
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn delete_secret(
    pool: &SqlitePool,
    key: &str,
    actor_id: i64,
    now: i64,
) -> Result<bool, StoreError> {
    let mut tx = pool.begin().await?;
    let deleted = sqlx::query("DELETE FROM admin_secrets WHERE key=?")
        .bind(key)
        .execute(&mut *tx)
        .await?;
    if deleted.rows_affected() > 0 {
        insert_audit_tx(&mut tx, actor_id, "secret_removed", key, &json!({}), now).await?;
    }
    tx.commit().await?;
    Ok(deleted.rows_affected() > 0)
}

pub async fn get_setting(pool: &SqlitePool, key: &str) -> Result<Option<String>, StoreError> {
    Ok(
        sqlx::query_scalar("SELECT value FROM admin_settings WHERE key=?")
            .bind(key)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn save_text_setting(
    pool: &SqlitePool,
    key: &str,
    value: &str,
    actor_id: i64,
    now: i64,
) -> Result<(), StoreError> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO admin_settings(key,value,updated_by,updated_at) VALUES(?,?,?,?) \
         ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_by=excluded.updated_by, updated_at=excluded.updated_at",
    )
    .bind(key)
    .bind(value)
    .bind(actor_id)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    insert_audit_tx(&mut tx, actor_id, "config_changed", key, &json!({}), now).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn create_oauth_state(
    pool: &SqlitePool,
    state_hash: &str,
    expires_at: i64,
    now: i64,
) -> Result<(), StoreError> {
    sqlx::query("INSERT INTO oauth_states(state_hash,expires_at,created_at) VALUES(?,?,?)")
        .bind(state_hash)
        .bind(expires_at)
        .bind(now)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn consume_oauth_state(
    pool: &SqlitePool,
    state_hash: &str,
    now: i64,
) -> Result<bool, StoreError> {
    let deleted = sqlx::query("DELETE FROM oauth_states WHERE state_hash=? AND expires_at>?")
        .bind(state_hash)
        .bind(now)
        .execute(pool)
        .await?;
    Ok(deleted.rows_affected() > 0)
}

pub async fn purge_expired_oauth_states(pool: &SqlitePool, now: i64) -> Result<(), StoreError> {
    sqlx::query("DELETE FROM oauth_states WHERE expires_at<=?")
        .bind(now)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn create_admin_from_google(
    pool: &SqlitePool,
    email: &str,
    random_password_hash: &str,
    now: i64,
) -> Result<i64, StoreError> {
    let mut tx = pool.begin().await?;
    let id = sqlx::query_scalar::<_, i64>(
        "INSERT INTO admins(username,password_hash,active,created_at) VALUES(?,?,1,?) RETURNING id",
    )
    .bind(email)
    .bind(random_password_hash)
    .bind(now)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| {
        if e.to_string().contains("UNIQUE") {
            StoreError::Conflict("That admin account already exists")
        } else {
            StoreError::Database(e)
        }
    })?;
    insert_audit_tx(&mut tx, id, "admin_created_google", email, &json!({}), now).await?;
    tx.commit().await?;
    Ok(id)
}

pub async fn set_roster_bulk(
    pool: &SqlitePool,
    status: RosterStatus,
    slug_pattern: Option<&str>,
    actor_id: i64,
    now: i64,
) -> Result<u64, StoreError> {
    let mut tx = pool.begin().await?;
    let updated = match slug_pattern {
        Some(pattern) => {
            sqlx::query(
                "UPDATE elections SET roster_status=? WHERE roster_status<>? AND slug LIKE ?",
            )
            .bind(status.as_str())
            .bind(status.as_str())
            .bind(pattern)
            .execute(&mut *tx)
            .await?
        }
        None => {
            sqlx::query("UPDATE elections SET roster_status=? WHERE roster_status<>?")
                .bind(status.as_str())
                .bind(status.as_str())
                .execute(&mut *tx)
                .await?
        }
    };
    let count = updated.rows_affected();
    if count > 0 {
        insert_audit_tx(
            &mut tx,
            actor_id,
            "roster_bulk_changed",
            slug_pattern.unwrap_or("all"),
            &json!({ "roster_status": status.as_str(), "count": count }),
            now,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(count)
}
