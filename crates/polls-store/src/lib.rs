//! SQLite persistence for The Polls. All timestamps are Unix seconds (i64).
#![forbid(unsafe_code)]

pub mod admin;
pub mod ballots;
pub mod elections;
pub mod error;
pub mod refunds;
pub mod retention;
pub mod seed;
pub mod tallies;

use std::str::FromStr;
use std::time::Duration;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};

pub use error::StoreError;

/// Connect to SQLite, run migrations and enable WAL + foreign keys.
/// In-memory URLs get a single connection so every query sees the same DB.
pub async fn connect(url: &str) -> Result<SqlitePool, StoreError> {
    let options = SqliteConnectOptions::from_str(url)?
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(8));
    let max_connections = if url.contains(":memory:") { 1 } else { 5 };
    let pool = SqlitePoolOptions::new()
        .max_connections(max_connections)
        .connect_with(options)
        .await?;
    Ok(pool)
}

/// Run all embedded migrations.
pub async fn migrate(pool: &SqlitePool) -> Result<(), StoreError> {
    sqlx::migrate!("./migrations").run(pool).await?;
    Ok(())
}

/// Cheap database liveness probe.
pub async fn ping(pool: &SqlitePool) -> Result<(), StoreError> {
    sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(pool)
        .await?;
    Ok(())
}

/// Consistent online backup using SQLite's `VACUUM INTO`, followed by an
/// integrity check on the copy. The destination file must not exist yet.
pub async fn backup_database(pool: &SqlitePool, dest_path: &str) -> Result<(), StoreError> {
    let escaped = dest_path.replace('\'', "''");
    let sql = format!("VACUUM INTO '{escaped}'");
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(pool)
        .await?;
    let options = SqliteConnectOptions::new().filename(dest_path);
    let dest = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await?;
    let check: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&dest)
        .await?;
    dest.close().await;
    if check != "ok" {
        return Err(StoreError::Seed(format!(
            "backup integrity check failed: {check}"
        )));
    }
    Ok(())
}
