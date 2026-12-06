use crate::payments::settle_reference;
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
    let refunds = sqlx::query_as::<_, (i64,String)>("SELECT p.ballot_id,p.refund_reference FROM payments p JOIN ballots b ON b.id=p.ballot_id WHERE p.refund_reference IS NOT NULL AND p.refund_status IN ('pending','processing') AND datetime(COALESCE(p.refund_last_checked_at,p.updated_at))<=datetime('now','-10 minutes') ORDER BY p.updated_at LIMIT 50")
        .fetch_all(&state.db).await?;
    for (ballot_id, reference) in refunds {
        let _ = refresh_refund_status(state, ballot_id, &reference).await;
    }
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
) -> Result<String, ()> {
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
    let body: Value = response.json().await.map_err(|_| ())?;
    let data = body
        .get("data")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .cloned()
        .or_else(|| body.get("data").filter(|v| v.is_object()).cloned())
        .ok_or(())?;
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
    Ok(normalized.into())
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
