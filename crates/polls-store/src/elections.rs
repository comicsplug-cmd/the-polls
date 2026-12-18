//! Election and candidate queries.

use polls_core::domain::{Candidate, Election, RosterStatus};
use sqlx::{FromRow, SqlitePool};

use crate::error::StoreError;

#[derive(FromRow)]
struct ElectionRow {
    id: i64,
    slug: String,
    title: String,
    region: String,
    election_date: String,
    open_at: i64,
    close_at: i64,
    included: i64,
    roster_status: String,
    source_url: String,
    source_label: String,
    force_closed_at: Option<i64>,
}

impl From<ElectionRow> for Election {
    fn from(row: ElectionRow) -> Self {
        Self {
            id: row.id,
            slug: row.slug,
            title: row.title,
            region: row.region,
            election_date: row.election_date,
            open_at: row.open_at,
            close_at: row.close_at,
            included: row.included != 0,
            roster_status: RosterStatus::parse(&row.roster_status)
                .unwrap_or(RosterStatus::PendingQa),
            source_url: row.source_url,
            source_label: row.source_label,
            force_closed_at: row.force_closed_at,
        }
    }
}

pub async fn list_elections(pool: &SqlitePool) -> Result<Vec<Election>, StoreError> {
    let rows = sqlx::query_as::<_, ElectionRow>(
        "SELECT id,slug,title,region,election_date,open_at,close_at,included,roster_status,source_url,source_label,force_closed_at \
         FROM elections ORDER BY election_date, title",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(Election::from).collect())
}

pub async fn get_election_by_slug(
    pool: &SqlitePool,
    slug: &str,
) -> Result<Option<Election>, StoreError> {
    let row = sqlx::query_as::<_, ElectionRow>(
        "SELECT id,slug,title,region,election_date,open_at,close_at,included,roster_status,source_url,source_label,force_closed_at \
         FROM elections WHERE slug=?",
    )
    .bind(slug)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(Election::from))
}

pub async fn get_election_by_id(
    pool: &SqlitePool,
    id: i64,
) -> Result<Option<Election>, StoreError> {
    let row = sqlx::query_as::<_, ElectionRow>(
        "SELECT id,slug,title,region,election_date,open_at,close_at,included,roster_status,source_url,source_label,force_closed_at \
         FROM elections WHERE id=?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(Election::from))
}

pub async fn list_candidates(
    pool: &SqlitePool,
    election_id: i64,
) -> Result<Vec<Candidate>, StoreError> {
    #[derive(FromRow)]
    struct CandidateRow {
        id: i64,
        party: String,
        name: String,
        running_mate: Option<String>,
    }
    let rows = sqlx::query_as::<_, CandidateRow>(
        "SELECT id,party,name,running_mate FROM candidates WHERE election_id=? ORDER BY party",
    )
    .bind(election_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Candidate {
            id: r.id,
            party: r.party,
            name: r.name,
            running_mate: r.running_mate,
        })
        .collect())
}

/// Candidate id for a party code in an election. Callers trim and uppercase
/// the party code first.
pub async fn find_candidate_id(
    pool: &SqlitePool,
    election_id: i64,
    party: &str,
) -> Result<Option<i64>, StoreError> {
    let id = sqlx::query_scalar("SELECT id FROM candidates WHERE election_id=? AND party=?")
        .bind(election_id)
        .bind(party)
        .fetch_optional(pool)
        .await?;
    Ok(id)
}
