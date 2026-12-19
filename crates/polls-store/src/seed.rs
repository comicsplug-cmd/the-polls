//! Seed elections and the bootstrap admin.
//!
//! Seeding is deliberately conservative:
//! - election metadata is upserted, but `roster_status` and `force_closed_at`
//!   are never overwritten, so an operator's QA sign-off survives a restart;
//! - the bootstrap admin's password hash is refreshed from the environment,
//!   but `active` is left alone so disabling the account persists.

use polls_core::domain::RosterStatus;
use polls_core::time::{now_unix, parse_rfc3339};
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::error::StoreError;

const SEED_JSON: &str = include_str!("../../../data/seed/elections.json");

#[derive(Deserialize)]
struct Seed {
    elections: Vec<SeedElection>,
}

#[derive(Deserialize)]
struct SeedElection {
    slug: String,
    title: String,
    region: String,
    election_date: String,
    open_at: String,
    close_at: String,
    included: bool,
    roster_status: String,
    source_url: String,
    source_label: String,
    candidates: Vec<SeedCandidate>,
}

#[derive(Deserialize)]
struct SeedCandidate {
    party: String,
    name: String,
    running_mate: Option<String>,
}

pub async fn seed_elections(pool: &SqlitePool) -> Result<(), StoreError> {
    let seed: Seed =
        serde_json::from_str(SEED_JSON).map_err(|e| StoreError::Seed(e.to_string()))?;
    let now = now_unix();
    // One transaction for the whole roster keeps startup fast now that the
    // seed covers every federal and state constituency.
    let mut tx = pool.begin().await?;
    for election in seed.elections {
        let open_at = parse_rfc3339(&election.open_at)
            .ok_or_else(|| StoreError::Seed(format!("bad open_at for {}", election.slug)))?;
        let close_at = parse_rfc3339(&election.close_at)
            .ok_or_else(|| StoreError::Seed(format!("bad close_at for {}", election.slug)))?;
        let roster =
            RosterStatus::parse(&election.roster_status).unwrap_or(RosterStatus::PendingQa);
        sqlx::query(
            "INSERT INTO elections(slug,title,region,election_date,open_at,close_at,included,roster_status,source_url,source_label,created_at) \
             VALUES(?,?,?,?,?,?,?,?,?,?,?) \
             ON CONFLICT(slug) DO UPDATE SET \
               title=excluded.title, region=excluded.region, election_date=excluded.election_date, \
               open_at=excluded.open_at, close_at=excluded.close_at, included=excluded.included, \
               source_url=excluded.source_url, source_label=excluded.source_label",
        )
        .bind(&election.slug)
        .bind(&election.title)
        .bind(&election.region)
        .bind(&election.election_date)
        .bind(open_at)
        .bind(close_at)
        .bind(i64::from(election.included))
        .bind(roster.as_str())
        .bind(&election.source_url)
        .bind(&election.source_label)
        .bind(now)
        .execute(&mut *tx)
        .await?;

        let election_id: i64 = sqlx::query_scalar("SELECT id FROM elections WHERE slug=?")
            .bind(&election.slug)
            .fetch_one(&mut *tx)
            .await?;

        for candidate in election.candidates {
            sqlx::query(
                "INSERT INTO candidates(election_id,party,name,running_mate) VALUES(?,?,?,?) \
                 ON CONFLICT(election_id,party) DO UPDATE SET name=excluded.name, running_mate=excluded.running_mate",
            )
            .bind(election_id)
            .bind(&candidate.party)
            .bind(&candidate.name)
            .bind(&candidate.running_mate)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Insert the bootstrap admin if missing, or refresh its hash if the
/// environment changed. Never flips a disabled account back to active.
pub async fn seed_admin(
    pool: &SqlitePool,
    username: &str,
    password_hash: &str,
) -> Result<(), StoreError> {
    let now = now_unix();
    sqlx::query(
        "INSERT INTO admins(username,password_hash,active,created_at) VALUES(?,?,1,?) \
         ON CONFLICT(username) DO UPDATE SET password_hash=excluded.password_hash",
    )
    .bind(username)
    .bind(password_hash)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}
