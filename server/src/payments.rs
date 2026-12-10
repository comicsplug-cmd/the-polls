use crate::error::ApiError;
use crate::metrics::Metrics;
use crate::models::{PaystackEnvelope, SettlementResult, SettlementRow, VerifiedTransaction};
use crate::prelude::*;
use crate::state::AppState;
use crate::util::{hmac256, is_terminal_status, parse_date, vote_code_for};

pub(crate) async fn settle_reference(
    state: &AppState,
    reference: &str,
    event: Option<(String, &str)>,
) -> Result<SettlementResult, ()> {
    let secret = state.config.paystack_secret.as_ref().ok_or(())?;
    let row = sqlx::query_as::<_, SettlementRow>("SELECT b.id AS ballot_id,b.election_id,b.status,p.base_amount_kobo,p.requested_amount_kobo,p.channel FROM payments p JOIN ballots b ON b.id=p.ballot_id WHERE p.reference=?")
        .bind(reference).fetch_optional(&state.db).await.map_err(|_|())?.ok_or(())?;
    if is_terminal_status(&row.status) {
        return Ok(SettlementResult::NoChange);
    }
    // Take exclusive ownership of verification. Only one worker may verify a
    // payment at a time; a crashed worker's claim is reclaimable after two
    // minutes so a ballot cannot be stranded in `verifying`.
    let claim_at = Utc::now().to_rfc3339();
    let claimed = sqlx::query(
        "UPDATE ballots SET status='verifying',verify_claim_at=? WHERE id=? AND (status='pending' OR (status IN ('verifying','abandoned') AND (verify_claim_at IS NULL OR datetime(verify_claim_at)<=datetime('now','-2 minutes'))))",
    )
    .bind(&claim_at)
    .bind(row.ballot_id)
    .execute(&state.db)
    .await
    .map_err(|_| ())?;
    if claimed.rows_affected() == 0 {
        return Ok(SettlementResult::NoChange);
    }
    let response = state
        .http
        .get(format!(
            "{}/transaction/verify/{}",
            state.config.paystack_api_base.trim_end_matches('/'),
            reference
        ))
        .bearer_auth(secret)
        .send()
        .await
        .map_err(|_| ())?;
    if !response.status().is_success() {
        return Err(());
    }
    let envelope: PaystackEnvelope<VerifiedTransaction> = response.json().await.map_err(|_| ())?;
    if !envelope.status {
        return Err(());
    }
    let tx_data = envelope.data.ok_or(())?;
    if tx_data.reference != reference {
        return Err(());
    }
    let now = Utc::now().to_rfc3339();
    let paid_success = tx_data.status.eq_ignore_ascii_case("success");
    // `amount` is what the customer actually paid. Paystack's fee is deducted
    // from the merchant payout; adding it back here would let an underpayment
    // count as a full ballot.
    let actual_amount = tx_data.amount;
    let fee = tx_data.fees;
    let currency_ok = tx_data
        .currency
        .as_deref()
        .unwrap_or("")
        .eq_ignore_ascii_case("NGN");
    let channel_ok = matches!(
        (
            row.channel.as_str(),
            tx_data
                .channel
                .as_deref()
                .unwrap_or("")
                .to_lowercase()
                .as_str(),
        ),
        ("card", "card") | ("transfer", "bank" | "bank_transfer")
    );
    let amount_ok =
        actual_amount >= row.base_amount_kobo && actual_amount >= row.requested_amount_kobo;
    let paid_at = tx_data.paid_at.as_deref().and_then(parse_date);
    // Loaded before the transaction begins: settlement timing must obey the
    // same console toggles as the public ballot, and the pool may hold only
    // one connection (as in tests).
    let effective = state.effective_config().await;
    let mut dbtx = state.db.begin().await.map_err(|_| ())?;
    if !paid_success {
        if matches!(
            tx_data.status.to_lowercase().as_str(),
            "failed" | "abandoned" | "reversed"
        ) {
            sqlx::query("UPDATE ballots SET status='abandoned',verify_claim_at=NULL WHERE id=? AND status='verifying' AND verify_claim_at=?")
                .bind(row.ballot_id)
                .bind(&claim_at)
                .execute(&mut *dbtx)
                .await
                .map_err(|_| ())?;
        }
        dbtx.commit().await.map_err(|_| ())?;
        return Ok(SettlementResult::NoChange);
    }
    if let Some((event_key, event_type)) = event {
        let inserted = sqlx::query(
            "INSERT OR IGNORE INTO webhook_events(event_key,event_type,received_at) VALUES(?,?,?)",
        )
        .bind(event_key)
        .bind(event_type)
        .bind(&now)
        .execute(&mut *dbtx)
        .await
        .map_err(|_| ())?;
        if inserted.rows_affected() == 0 {
            dbtx.commit().await.map_err(|_| ())?;
            return Ok(SettlementResult::DuplicateEvent);
        }
    }
    let current_status: String = sqlx::query_scalar("SELECT status FROM ballots WHERE id=?")
        .bind(row.ballot_id)
        .fetch_one(&mut *dbtx)
        .await
        .map_err(|_| ())?;
    if is_terminal_status(&current_status) {
        dbtx.commit().await.map_err(|_| ())?;
        return Ok(SettlementResult::NoChange);
    }
    let poll_times = sqlx::query_as::<_, (String,String,Option<String>,Option<String>)>("SELECT e.open_at,e.close_at,e.force_closed_at,p.transfer_expires_at FROM elections e JOIN payments p ON p.ballot_id=? WHERE e.id=?")
        .bind(row.ballot_id).bind(row.election_id).fetch_one(&mut *dbtx).await.map_err(|_|())?;
    let opening = parse_date(&poll_times.0).ok_or(())?;
    let cutoff = parse_date(&poll_times.1).ok_or(())?;
    let force_cutoff = poll_times.2.as_deref().and_then(parse_date);
    let transfer_cutoff = poll_times.3.as_deref().and_then(parse_date);
    let on_time = effective.demo_mode
        || paid_at
            .map(|p| {
                (effective.open_polls_now || p >= opening)
                    && p <= cutoff
                    && force_cutoff.map(|f| p <= f).unwrap_or(true)
                    && transfer_cutoff.map(|f| p <= f).unwrap_or(true)
            })
            .unwrap_or(false);
    let mut card_hash = None;
    if row.channel == "card"
        && let Some(signature) = tx_data
            .authorization
            .as_ref()
            .and_then(|a| a.signature.as_ref())
    {
        let key = state.config.card_fingerprint_hmac_key.as_deref();
        card_hash = key.map(|k| hmac256(k, &format!("card:{}:{}", row.election_id, signature)));
    }
    let mut duplicate_card = false;
    if paid_success
        && on_time
        && currency_ok
        && amount_ok
        && let Some(fingerprint) = &card_hash
    {
        let inserted = sqlx::query("INSERT OR IGNORE INTO card_locks(election_id,card_fingerprint,ballot_id,created_at) VALUES(?,?,?,?)")
            .bind(row.election_id).bind(fingerprint).bind(row.ballot_id).bind(&now)
            .execute(&mut *dbtx).await.map_err(|_|())?;
        duplicate_card = inserted.rows_affected() == 0;
    }
    let should_refund = !on_time || !currency_ok || !channel_ok || !amount_ok || duplicate_card;
    // The public ballot code is derived from the verified Paystack transaction.
    // It is one-way (HMAC), election-scoped, and never reveals the candidate or
    // the private payment reference. It uses its own key where one is
    // configured, so the card fingerprint and the ballot code are not two
    // outputs of the same secret.
    let vote_code = state
        .config
        .vote_code_hmac_key
        .as_deref()
        .map(|key| vote_code_for(key, row.election_id, &poll_times.1, &tx_data.id.to_string()));
    sqlx::query("UPDATE payments SET actual_amount_kobo=?,fee_kobo=?,provider_transaction_id=?,paid_at=?,authorization_hash=?,updated_at=? WHERE ballot_id=?")
        .bind(actual_amount).bind(fee).bind(tx_data.id).bind(tx_data.paid_at.clone()).bind(card_hash).bind(&now).bind(row.ballot_id)
        .execute(&mut *dbtx).await.map_err(|_|())?;
    let applied = if should_refund {
        sqlx::query("UPDATE ballots SET status='refund_pending',vote_code=?,verify_claim_at=NULL WHERE id=? AND status='verifying' AND verify_claim_at=?")
            .bind(vote_code.as_deref()).bind(row.ballot_id).bind(&claim_at)
            .execute(&mut *dbtx).await.map_err(|_|())?.rows_affected()
    } else {
        sqlx::query("UPDATE ballots SET status='counted',counted_at=?,vote_code=?,verify_claim_at=NULL WHERE id=? AND status='verifying' AND verify_claim_at=?")
            .bind(&now).bind(vote_code.as_deref()).bind(row.ballot_id).bind(&claim_at)
            .execute(&mut *dbtx).await.map_err(|_|())?.rows_affected()
    };
    // A zero-row final update means another worker reclaimed and settled the
    // ballot after our two-minute claim expired. Do not double-apply.
    if applied == 0 {
        dbtx.rollback().await.map_err(|_| ())?;
        return Ok(SettlementResult::NoChange);
    }
    dbtx.commit().await.map_err(|_| ())?;
    if should_refund {
        let actual = actual_amount.max(0);
        Metrics::inc(&state.metrics.refunds_requested);
        let _ = request_refund(state, row.ballot_id, actual).await;
        return Ok(SettlementResult::RefundRequired);
    }
    Metrics::inc(&state.metrics.ballots_counted);
    Ok(SettlementResult::Counted)
}

pub(crate) async fn request_refund(
    state: &AppState,
    ballot_id: i64,
    amount: i64,
) -> Result<(), ()> {
    let Some(secret) = state.config.paystack_secret.as_ref() else {
        return Err(());
    };
    let record = sqlx::query_as::<_, (Option<String>, Option<String>, Option<i64>, Option<String>, Option<String>)>("SELECT provider_transaction_id,reference,actual_amount_kobo,refund_reference,refund_status FROM payments WHERE ballot_id=?")
        .bind(ballot_id).fetch_optional(&state.db).await.map_err(|_|())?.ok_or(())?;
    if record.2.unwrap_or(0) <= 0 || amount <= 0 {
        mark_refund_attention(&state.db, ballot_id).await;
        return Err(());
    }
    if matches!(record.4.as_deref(), Some("processed" | "success")) {
        let _ = sqlx::query("UPDATE ballots SET status='refunded' WHERE id=?")
            .bind(ballot_id)
            .execute(&state.db)
            .await;
        return Ok(());
    }
    if matches!(
        record.4.as_deref(),
        Some("pending" | "processing" | "needs_attention")
    ) {
        return Ok(());
    }
    let fresh_reference = format!("rf_{}", hex::encode(random::<[u8; 16]>()));
    let idempotency_reference = if matches!(record.4.as_deref(), Some("failed" | "rejected")) {
        fresh_reference
    } else {
        record.3.clone().unwrap_or(fresh_reference)
    };
    let mut tx = state.db.begin().await.map_err(|_| ())?;
    sqlx::query("UPDATE ballots SET status='refunding' WHERE id=? AND status IN ('refund_pending','refund_failed')")
        .bind(ballot_id).execute(&mut *tx).await.map_err(|_|())?;
    sqlx::query("UPDATE payments SET refund_status='pending',refund_reference=?,updated_at=? WHERE ballot_id=?")
        .bind(&idempotency_reference).bind(Utc::now().to_rfc3339()).bind(ballot_id).execute(&mut *tx).await.map_err(|_|())?;
    tx.commit().await.map_err(|_| ())?;
    let identifier = record.0.or(record.1).ok_or(())?;
    // Omitting `amount` asks Paystack for the full transaction refund, and its `reference`
    // makes retries idempotent. Paystack's processing fee is not returned.
    let payload =
        json!({"transaction":identifier,"currency":"NGN","reference":idempotency_reference});
    let response = match state
        .http
        .post(format!(
            "{}/refund",
            state.config.paystack_api_base.trim_end_matches('/')
        ))
        .bearer_auth(secret)
        .json(&payload)
        .send()
        .await
    {
        Ok(r) => r,
        Err(_) => {
            mark_refund_attention(&state.db, ballot_id).await;
            return Err(());
        }
    };
    let body: Value = match response.json().await {
        Ok(body) => body,
        Err(_) => {
            mark_refund_attention(&state.db, ballot_id).await;
            return Err(());
        }
    };
    let status = body
        .pointer("/data/status")
        .and_then(Value::as_str)
        .unwrap_or("pending");
    if body.get("status").and_then(Value::as_bool) == Some(true) {
        sqlx::query("UPDATE payments SET refund_status=?,updated_at=? WHERE ballot_id=?")
            .bind(status)
            .bind(Utc::now().to_rfc3339())
            .bind(ballot_id)
            .execute(&state.db)
            .await
            .map_err(|_| ())?;
        if status.eq_ignore_ascii_case("processed") || status.eq_ignore_ascii_case("success") {
            sqlx::query("UPDATE ballots SET status='refunded' WHERE id=? AND status='refunding'")
                .bind(ballot_id)
                .execute(&state.db)
                .await
                .map_err(|_| ())?;
        } else if status.eq_ignore_ascii_case("failed")
            || status.eq_ignore_ascii_case("rejected")
            || status.eq_ignore_ascii_case("needs-attention")
        {
            let normalized = if status.eq_ignore_ascii_case("needs-attention") {
                "needs_attention"
            } else {
                status
            };
            sqlx::query("UPDATE payments SET refund_status=? WHERE ballot_id=?")
                .bind(normalized)
                .bind(ballot_id)
                .execute(&state.db)
                .await
                .map_err(|_| ())?;
            sqlx::query(
                "UPDATE ballots SET status='refund_failed' WHERE id=? AND status='refunding'",
            )
            .bind(ballot_id)
            .execute(&state.db)
            .await
            .map_err(|_| ())?;
        }
    } else {
        mark_refund_attention(&state.db, ballot_id).await;
        return Err(());
    }
    Ok(())
}

pub(crate) async fn mark_refund_attention(db: &SqlitePool, ballot_id: i64) {
    let now = Utc::now().to_rfc3339();
    let _ = sqlx::query("UPDATE payments SET refund_status='needs_attention',refund_last_checked_at=?,updated_at=? WHERE ballot_id=?")
        .bind(&now).bind(&now).bind(ballot_id).execute(db).await;
    let _ = sqlx::query("UPDATE ballots SET status='refund_failed' WHERE id=? AND status IN ('refund_pending','refunding')")
        .bind(ballot_id).execute(db).await;
}

pub(crate) async fn handle_refund_webhook(
    state: &AppState,
    value: &Value,
    event_type: &str,
) -> Response {
    let reference = value
        .pointer("/data/transaction/reference")
        .and_then(Value::as_str)
        .or_else(|| value.pointer("/data/reference").and_then(Value::as_str))
        .unwrap_or("");
    let refund_status = value
        .pointer("/data/status")
        .and_then(Value::as_str)
        .unwrap_or("");
    let event_source = format!(
        "{}:{}:{}",
        event_type,
        reference,
        value
            .pointer("/data/id")
            .map(Value::to_string)
            .unwrap_or_default()
    );
    let event_key = hex::encode(Sha256::digest(event_source.as_bytes()));
    let mut tx = match state.db.begin().await {
        Ok(tx) => tx,
        Err(_) => {
            return ApiError::response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Refund event could not be processed",
            );
        }
    };
    let inserted = sqlx::query(
        "INSERT OR IGNORE INTO webhook_events(event_key,event_type,received_at) VALUES(?,?,?)",
    )
    .bind(event_key)
    .bind(event_type)
    .bind(Utc::now().to_rfc3339())
    .execute(&mut *tx)
    .await;
    match inserted {
        Ok(result) if result.rows_affected() == 0 => {
            let _ = tx.commit().await;
            return (StatusCode::OK, "ok").into_response();
        }
        Err(_) => {
            return ApiError::response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Refund event could not be processed",
            );
        }
        _ => {}
    }
    let refund_reference = value
        .pointer("/data/reference")
        .and_then(Value::as_str)
        .unwrap_or("");
    let provider_id = value
        .pointer("/data/transaction/id")
        .map(|id| id.to_string());
    let ballot_id = sqlx::query_scalar::<_, i64>("SELECT ballot_id FROM payments WHERE refund_reference=? OR reference=? OR provider_transaction_id=? LIMIT 1")
        .bind(refund_reference).bind(reference).bind(provider_id).fetch_optional(&mut *tx).await.unwrap_or(None);
    if let Some(ballot_id) = ballot_id {
        let processed =
            event_type == "refund.processed" || refund_status.eq_ignore_ascii_case("processed");
        let failed = event_type == "refund.failed"
            || refund_status.eq_ignore_ascii_case("failed")
            || refund_status.eq_ignore_ascii_case("rejected");
        let status = if processed {
            "processed"
        } else if failed {
            "failed"
        } else if refund_status.eq_ignore_ascii_case("needs-attention") {
            "needs_attention"
        } else {
            refund_status
        };
        let _ = sqlx::query("UPDATE payments SET refund_status=?,refund_last_checked_at=?,updated_at=? WHERE ballot_id=?")
            .bind(status).bind(Utc::now().to_rfc3339()).bind(Utc::now().to_rfc3339()).bind(ballot_id).execute(&mut *tx).await;
        if processed {
            let _ = sqlx::query("UPDATE ballots SET status='refunded' WHERE id=? AND status IN ('refunding','refund_pending','refund_failed')").bind(ballot_id).execute(&mut *tx).await;
        } else if failed || status == "needs_attention" {
            let _ = sqlx::query("UPDATE ballots SET status='refund_failed' WHERE id=?")
                .bind(ballot_id)
                .execute(&mut *tx)
                .await;
        }
    }
    if tx.commit().await.is_err() {
        return ApiError::response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Refund event could not be processed",
        );
    }
    (StatusCode::OK, "ok").into_response()
}
