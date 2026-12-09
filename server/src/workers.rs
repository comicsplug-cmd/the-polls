use crate::metrics::Metrics;
use crate::payments::{request_refund, settle_reference};
use crate::prelude::*;
use crate::state::AppState;
use crate::util::parse_date;

pub(crate) async fn retention_worker(state: AppState) {
    let mut tick = interval(Duration::from_secs(5 * 60));
    loop {
        tick.tick().await;
        if let Err(error) = run_reconciliation(&state).await {
            error!("payment reconciliation failed: {}", error);
        }
        if let Err(error) = run_retention(&state.db).await {
            error!("privacy retention job failed: {}", error);
        }
    }
}

/// What a refund status poll learned from the provider.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RefundRefresh {
    /// The provider returned a record and the local row now matches it.
    Updated,
    /// The provider holds no refund for this reference. The request may never
    /// have reached it, so the caller must re-issue under the same idempotency
    /// key rather than keep polling a refund that does not exist.
    NotFound,
}

/// Refunds that were decided but never reached the provider.
///
/// Settlement commits the ballot to `refund_pending` and only then calls
/// Paystack. A crash in that gap — or a request that never left the process —
/// leaves a paying customer with neither a counted ballot nor a refund, and
/// nothing else retries it: the reconciliation pass below only *reads* status
/// for rows that already carry a `refund_reference`. This closes that gap.
pub(crate) async fn sweep_unsent_refunds(state: &AppState) -> Result<u64, sqlx::Error> {
    let orphans = sqlx::query_as::<_, (i64, i64)>(
        "SELECT b.id, COALESCE(p.actual_amount_kobo,p.requested_amount_kobo) \
         FROM ballots b JOIN payments p ON p.ballot_id=b.id \
         WHERE b.status='refund_pending' AND p.refund_reference IS NULL \
           AND datetime(b.created_at)<=datetime('now','-10 minutes') \
         ORDER BY b.created_at LIMIT 25",
    )
    .fetch_all(&state.db)
    .await?;
    let mut sent = 0_u64;
    for (ballot_id, amount) in orphans {
        if request_refund(state, ballot_id, amount).await.is_ok() {
            sent += 1;
        }
    }
    if sent > 0 {
        Metrics::add(&state.metrics.refunds_reissued, sent);
        error!(
            "operations alert: re-issued {} refund request(s) that never reached the provider",
            sent
        );
    }
    Ok(sent)
}

pub(crate) async fn run_reconciliation(state: &AppState) -> Result<(), sqlx::Error> {
    let pending = sqlx::query_as::<_, (String,String,Option<String>)>("SELECT p.reference,b.status,p.transfer_expires_at FROM payments p JOIN ballots b ON b.id=p.ballot_id WHERE b.status IN ('pending','verifying') AND datetime(b.created_at)<=datetime('now','-5 minutes') ORDER BY b.created_at LIMIT 50")
        .fetch_all(&state.db).await?;
    for (reference, _, expiry) in pending {
        let _ = settle_reference(state, &reference, None).await;
        if expiry
            .as_deref()
            .and_then(parse_date)
            .is_some_and(|d| d <= Utc::now())
        {
            // Only abandon a ballot no worker is actively verifying. A stuck
            // `verifying` row is reclaimed by the two-minute claim timeout.
            let _ = sqlx::query("UPDATE ballots SET status='abandoned' WHERE id=(SELECT ballot_id FROM payments WHERE reference=?) AND status='pending'")
                .bind(&reference).execute(&state.db).await;
        }
    }
    let refunds = sqlx::query_as::<_, (i64,String,i64)>("SELECT p.ballot_id,p.refund_reference,COALESCE(p.actual_amount_kobo,p.requested_amount_kobo) FROM payments p JOIN ballots b ON b.id=p.ballot_id WHERE p.refund_reference IS NOT NULL AND p.refund_status IN ('pending','processing') AND datetime(COALESCE(p.refund_last_checked_at,p.updated_at))<=datetime('now','-10 minutes') ORDER BY p.updated_at LIMIT 50")
        .fetch_all(&state.db).await?;
    for (ballot_id, reference, amount) in refunds {
        // A transport failure leaves the row untouched so the next tick retries
        // the read. A provider that has no record of the reference is a
        // different fault: the request never landed, so re-issue it. Paystack
        // deduplicates on the reference we already stored, which is what makes
        // the retry safe.
        match refresh_refund_status(state, ballot_id, &reference).await {
            Ok(RefundRefresh::NotFound) => {
                error!(
                    "operations alert: provider has no record of refund {}; re-issuing",
                    reference
                );
                let _ = request_refund(state, ballot_id, amount).await;
            }
            Ok(RefundRefresh::Updated) => {}
            Err(()) => {}
        }
    }
    sweep_unsent_refunds(state).await?;
    let stuck: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ballots WHERE status IN ('pending','verifying') AND datetime(created_at)<=datetime('now','-15 minutes')")
        .fetch_one(&state.db).await?;
    let attention: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ballots WHERE status='refund_failed'")
            .fetch_one(&state.db)
            .await?;
    if stuck > 0 || attention > 0 {
        error!(
            "operations alert: {} stuck payments, {} refunds need attention",
            stuck, attention
        );
    }
    Ok(())
}

pub(crate) async fn refresh_refund_status(
    state: &AppState,
    ballot_id: i64,
    reference: &str,
) -> Result<RefundRefresh, ()> {
    let Some(secret) = state.config.paystack_secret.as_ref() else {
        return Err(());
    };
    let url = format!(
        "{}/refund?reference={}",
        state.config.paystack_api_base.trim_end_matches('/'),
        reference
    );
    let response = state
        .http
        .get(url)
        .bearer_auth(secret)
        .send()
        .await
        .map_err(|_| ())?;
    if !response.status().is_success() {
        return Err(());
    }
    let body: Value = response.json().await.map_err(|_| ())?;
    let data = body
        .get("data")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .cloned()
        .or_else(|| body.get("data").filter(|v| v.is_object()).cloned());
    // An empty result is not a status: it means the provider never recorded
    // this refund. Reporting it as `pending` (the old behaviour) polled a
    // refund that would never exist. Leave the row untouched and let the
    // caller re-issue.
    let Some(data) = data else {
        return Ok(RefundRefresh::NotFound);
    };
    let provider_status = data
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("pending");
    let normalized = match provider_status.to_lowercase().as_str() {
        "processed" | "success" => "processed",
        "failed" | "rejected" => "failed",
        "needs-attention" | "needs_attention" => "needs_attention",
        "processing" => "processing",
        _ => "pending",
    };
    let now = Utc::now().to_rfc3339();
    sqlx::query("UPDATE payments SET refund_status=?,refund_last_checked_at=?,updated_at=? WHERE ballot_id=?")
        .bind(normalized).bind(&now).bind(&now).bind(ballot_id).execute(&state.db).await.map_err(|_|())?;
    let ballot_status = if normalized == "processed" {
        "refunded"
    } else if normalized == "failed" || normalized == "needs_attention" {
        "refund_failed"
    } else {
        "refunding"
    };
    sqlx::query("UPDATE ballots SET status=? WHERE id=? AND status IN ('refund_pending','refunding','refund_failed')")
        .bind(ballot_status).bind(ballot_id).execute(&state.db).await.map_err(|_|())?;
    Ok(RefundRefresh::Updated)
}

pub(crate) async fn run_retention(db: &SqlitePool) -> Result<(), sqlx::Error> {
    let now = Utc::now().to_rfc3339();
    let cutoff60 = (Utc::now() - ChronoDuration::days(60)).to_rfc3339();
    let cutoff365 = (Utc::now() - ChronoDuration::days(365)).to_rfc3339();
    let mut tx = db.begin().await?;
    let elections = sqlx::query_as::<_, (i64,)>(
        "SELECT id FROM elections WHERE datetime(close_at)<=datetime(?)",
    )
    .bind(&cutoff60)
    .fetch_all(&mut *tx)
    .await?;
    let mut detached = 0_i64;
    for (election_id,) in elections {
        sqlx::query("INSERT INTO tally_archives(election_id,candidate_label,party,total,archived_at) SELECT e.id,c.name,c.party,COUNT(b.id),? FROM elections e JOIN candidates c ON c.election_id=e.id LEFT JOIN ballots b ON b.candidate_id=c.id AND b.status='counted' WHERE e.id=? GROUP BY c.id ON CONFLICT(election_id,party) DO UPDATE SET candidate_label=excluded.candidate_label,total=excluded.total,archived_at=excluded.archived_at")
            .bind(&now).bind(election_id).execute(&mut *tx).await?;
        let result = sqlx::query("UPDATE ballots SET candidate_id=NULL,location=NULL,detached_at=? WHERE election_id=? AND candidate_id IS NOT NULL")
            .bind(&now).bind(election_id).execute(&mut *tx).await?;
        detached += result.rows_affected() as i64;
    }
    let mut purged = 0_i64;
    let old_elections = sqlx::query_as::<_, (i64,)>(
        "SELECT id FROM elections WHERE datetime(close_at)<=datetime(?)",
    )
    .bind(&cutoff365)
    .fetch_all(&mut *tx)
    .await?;
    for (election_id,) in old_elections {
        let result = sqlx::query(
            "DELETE FROM payments WHERE ballot_id IN (SELECT id FROM ballots WHERE election_id=?)",
        )
        .bind(election_id)
        .execute(&mut *tx)
        .await?;
        purged += result.rows_affected() as i64;
        sqlx::query("DELETE FROM card_locks WHERE election_id=?")
            .bind(election_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE ballots SET card_fingerprint=NULL,device_fingerprint=NULL,accepted_terms_at=NULL,accepted_terms_version=NULL WHERE election_id=?")
            .bind(election_id).execute(&mut *tx).await?;
    }
    sqlx::query("DELETE FROM webhook_events WHERE datetime(received_at)<=datetime(?)")
        .bind(&cutoff365)
        .execute(&mut *tx)
        .await?;
    // Expired admin sessions were only ever removed by an explicit logout, so
    // every sign-in left a row behind forever.
    sqlx::query("DELETE FROM admin_sessions WHERE datetime(expires_at)<=datetime(?)")
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    if detached > 0 || purged > 0 {
        sqlx::query(
            "INSERT INTO privacy_purge_log(detached_ballots,purged_payments,ran_at) VALUES(?,?,?)",
        )
        .bind(detached)
        .bind(purged)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}
