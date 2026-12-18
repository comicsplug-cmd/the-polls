//! Privacy retention: archive once at close+60d, detach candidate/location
//! links, purge payment support data at close+365d.

use sqlx::SqlitePool;

use crate::error::StoreError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RetentionReport {
    pub archived_elections: usize,
    pub detached_ballots: i64,
    pub purged_payments: i64,
}

/// Run the retention pass. Idempotent: an election is archived exactly once
/// (checked by the presence of rows in `tally_archives`) before its ballots
/// are detached. Re-running this never rewrites archived totals.
pub async fn run_retention(pool: &SqlitePool, now: i64) -> Result<RetentionReport, StoreError> {
    const DAY: i64 = 86_400;
    let cutoff60 = now - 60 * DAY;
    let cutoff365 = now - 365 * DAY;

    let mut tx = pool.begin().await?;
    let mut report = RetentionReport::default();

    let elections_60: Vec<i64> = sqlx::query_scalar("SELECT id FROM elections WHERE close_at <= ?")
        .bind(cutoff60)
        .fetch_all(&mut *tx)
        .await?;
    for election_id in elections_60 {
        let already: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM tally_archives WHERE election_id=?")
                .bind(election_id)
                .fetch_one(&mut *tx)
                .await?;
        if already == 0 {
            sqlx::query(
                "INSERT INTO tally_archives(election_id,party,candidate_label,total,archived_at) \
                 SELECT c.election_id, c.party, c.name, COUNT(b.id), ? \
                 FROM candidates c LEFT JOIN ballots b ON b.candidate_id=c.id AND b.status='counted' \
                 WHERE c.election_id=? GROUP BY c.id",
            )
            .bind(now)
            .bind(election_id)
            .execute(&mut *tx)
            .await?;
            report.archived_elections += 1;
        }
        let detached = sqlx::query(
            "UPDATE ballots SET candidate_id=NULL, location=NULL, detached_at=? \
             WHERE election_id=? AND (candidate_id IS NOT NULL OR location IS NOT NULL)",
        )
        .bind(now)
        .bind(election_id)
        .execute(&mut *tx)
        .await?;
        report.detached_ballots += detached.rows_affected() as i64;
    }

    let elections_365: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM elections WHERE close_at <= ?")
            .bind(cutoff365)
            .fetch_all(&mut *tx)
            .await?;
    for election_id in elections_365 {
        let purged = sqlx::query(
            "DELETE FROM payments WHERE ballot_id IN (SELECT id FROM ballots WHERE election_id=?)",
        )
        .bind(election_id)
        .execute(&mut *tx)
        .await?;
        report.purged_payments += purged.rows_affected() as i64;
        sqlx::query("DELETE FROM card_locks WHERE election_id=?")
            .bind(election_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE ballots SET card_fingerprint=NULL, device_fingerprint=NULL, accepted_terms_at=NULL, accepted_terms_version=NULL WHERE election_id=?",
        )
        .bind(election_id)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query("DELETE FROM webhook_events WHERE received_at <= ?")
        .bind(cutoff365)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM admin_sessions WHERE expires_at <= ?")
        .bind(now)
        .execute(&mut *tx)
        .await?;

    if report.detached_ballots > 0 || report.purged_payments > 0 {
        sqlx::query(
            "INSERT INTO privacy_purge_log(detached_ballots,purged_payments,ran_at) VALUES(?,?,?)",
        )
        .bind(report.detached_ballots)
        .bind(report.purged_payments)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(report)
}
