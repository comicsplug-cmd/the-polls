//! Tally queries. Live tallies read counted ballots; once an election has a
//! frozen archive, the archive wins.

use std::collections::HashMap;

use polls_core::domain::{Tally, TallyRow};
use sqlx::SqlitePool;

use crate::error::StoreError;

pub async fn load_tally(
    pool: &SqlitePool,
    election_id: i64,
    title: &str,
) -> Result<Tally, StoreError> {
    let archived: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT party, candidate_label, total FROM tally_archives WHERE election_id=? ORDER BY total DESC, party",
    )
    .bind(election_id)
    .fetch_all(pool)
    .await?;

    if !archived.is_empty() {
        let updated_at: Option<i64> =
            sqlx::query_scalar("SELECT MAX(archived_at) FROM tally_archives WHERE election_id=?")
                .bind(election_id)
                .fetch_one(pool)
                .await?;
        let results: Vec<TallyRow> = archived
            .into_iter()
            .map(|(party, name, total)| TallyRow {
                party,
                name,
                running_mate: None,
                total,
            })
            .collect();
        let total_counted = results.iter().map(|r| r.total).sum();
        return Ok(Tally {
            election: title.to_owned(),
            total_counted,
            updated_at,
            results,
        });
    }

    let rows: Vec<(String, String, Option<String>, i64)> = sqlx::query_as(
        "SELECT c.party, c.name, c.running_mate, COUNT(b.id) \
         FROM candidates c LEFT JOIN ballots b ON b.candidate_id=c.id AND b.status='counted' \
         WHERE c.election_id=? GROUP BY c.id ORDER BY COUNT(b.id) DESC, c.party",
    )
    .bind(election_id)
    .fetch_all(pool)
    .await?;
    let updated_at: Option<i64> = sqlx::query_scalar(
        "SELECT MAX(counted_at) FROM ballots WHERE election_id=? AND status='counted'",
    )
    .bind(election_id)
    .fetch_one(pool)
    .await?;
    let results: Vec<TallyRow> = rows
        .into_iter()
        .map(|(party, name, running_mate, total)| TallyRow {
            party,
            name,
            running_mate,
            total,
        })
        .collect();
    let total_counted = results.iter().map(|r| r.total).sum();
    Ok(Tally {
        election: title.to_owned(),
        total_counted,
        updated_at,
        results,
    })
}

/// Every election's tally keyed by slug in one pass (4 queries total rather
/// than 3 per election). Order matches `list_elections`.
pub async fn list_tallies(pool: &SqlitePool) -> Result<Vec<(String, Tally)>, StoreError> {
    let elections: Vec<(i64, String, String)> =
        sqlx::query_as("SELECT id, slug, title FROM elections ORDER BY election_date, title")
            .fetch_all(pool)
            .await?;

    let live_rows: Vec<(i64, String, String, Option<String>, i64)> = sqlx::query_as(
        "SELECT c.election_id, c.party, c.name, c.running_mate, COUNT(b.id) \
         FROM candidates c LEFT JOIN ballots b ON b.candidate_id=c.id AND b.status='counted' \
         GROUP BY c.id ORDER BY c.election_id, COUNT(b.id) DESC, c.party",
    )
    .fetch_all(pool)
    .await?;
    let mut live: HashMap<i64, Vec<TallyRow>> = HashMap::new();
    for (election_id, party, name, running_mate, total) in live_rows {
        live.entry(election_id).or_default().push(TallyRow {
            party,
            name,
            running_mate,
            total,
        });
    }

    let archive_rows: Vec<(i64, String, String, i64)> = sqlx::query_as(
        "SELECT election_id, party, candidate_label, total FROM tally_archives ORDER BY election_id, total DESC, party",
    )
    .fetch_all(pool)
    .await?;
    let mut archived: HashMap<i64, Vec<TallyRow>> = HashMap::new();
    for (election_id, party, name, total) in archive_rows {
        archived.entry(election_id).or_default().push(TallyRow {
            party,
            name,
            running_mate: None,
            total,
        });
    }

    let live_updated: Vec<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT election_id, MAX(counted_at) FROM ballots WHERE status='counted' GROUP BY election_id",
    )
    .fetch_all(pool)
    .await?;
    let mut live_updated: HashMap<i64, Option<i64>> = live_updated.into_iter().collect();

    let archive_updated: Vec<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT election_id, MAX(archived_at) FROM tally_archives GROUP BY election_id",
    )
    .fetch_all(pool)
    .await?;
    let archive_updated: HashMap<i64, Option<i64>> = archive_updated.into_iter().collect();

    let mut out = Vec::with_capacity(elections.len());
    for (id, slug, title) in elections {
        let (results, updated_at) = if let Some(rows) = archived.remove(&id) {
            let updated = archive_updated.get(&id).copied().flatten();
            (rows, updated)
        } else {
            let rows = live.remove(&id).unwrap_or_default();
            let updated = live_updated.remove(&id).flatten();
            (rows, updated)
        };
        let total_counted = results.iter().map(|r| r.total).sum();
        out.push((
            slug,
            Tally {
                election: title,
                total_counted,
                updated_at,
                results,
            },
        ));
    }
    Ok(out)
}
