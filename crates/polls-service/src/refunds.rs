//! Refund requests, provider status polling and refund webhooks.

use polls_core::crypto::{random_hex, sha256_hex};
use polls_core::domain::BallotStatus;
use polls_core::time::now_unix;
use polls_store::ballots;
use polls_store::refunds::{self, RefundClaim, RefundKind, RefundQueueRow};
use serde_json::Value;

use crate::error::ServiceError;
use crate::metrics::Metrics;
use crate::paystack::{self, PaystackError};
use crate::state::App;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefundOutcome {
    Processed,
    Submitted,
    InProgress,
    AlreadyDone,
    NoClaim,
    NeedsAttention,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefundRefresh {
    Updated,
    NotFound,
}

/// Request a full or surplus refund. The claim is taken atomically before the
/// provider call, so a second caller can never send a second refund.
pub async fn request_refund(
    app: &App,
    ballot_id: i64,
    kind: RefundKind,
    now: i64,
) -> Result<RefundOutcome, ServiceError> {
    let secret = app
        .config
        .paystack_secret
        .as_deref()
        .ok_or_else(|| ServiceError::Config("Payment provider is not configured".into()))?;
    let new_reference = format!("rf_{}", random_hex::<16>());
    let claim = refunds::claim_refund(&app.db, ballot_id, kind, &new_reference, now).await?;
    let data = match claim {
        RefundClaim::AlreadyDone => return Ok(RefundOutcome::AlreadyDone),
        RefundClaim::InProgress => return Ok(RefundOutcome::InProgress),
        RefundClaim::NoClaim => return Ok(RefundOutcome::NoClaim),
        RefundClaim::Claimed(data) => data,
    };
    let amount = match data.kind {
        RefundKind::Full => None,
        RefundKind::Surplus => Some(data.amount_kobo),
    };
    match paystack::request_refund(
        &app.http,
        &app.config.paystack_api_base,
        secret,
        &data.provider_identifier,
        &data.refund_reference,
        amount,
    )
    .await
    {
        Ok(provider) => {
            let normalized = paystack::normalize_refund_status(&provider.status);
            refunds::update_refund_status(&app.db, ballot_id, normalized, data.kind, now).await?;
            Ok(match normalized {
                "processed" => RefundOutcome::Processed,
                "failed" | "needs_attention" => RefundOutcome::NeedsAttention,
                _ => RefundOutcome::Submitted,
            })
        }
        Err(PaystackError::Transport(message)) => {
            // Outcome unknown: leave the claim pending so the worker can poll
            // or re-issue under the same idempotency reference.
            Err(ServiceError::PaymentProvider(format!(
                "Payment provider did not confirm the refund request ({message}); it will be re-checked automatically."
            )))
        }
        Err(PaystackError::Rejected(message)) => {
            tracing::warn!(%message, "provider rejected refund request");
            refunds::update_refund_status(&app.db, ballot_id, "needs_attention", data.kind, now)
                .await?;
            Ok(RefundOutcome::NeedsAttention)
        }
    }
}

pub async fn refresh_refund(
    app: &App,
    ballot_id: i64,
    refund_reference: &str,
    kind: RefundKind,
    now: i64,
) -> Result<RefundRefresh, ServiceError> {
    let secret = app
        .config
        .paystack_secret
        .as_deref()
        .ok_or_else(|| ServiceError::Config("Payment provider is not configured".into()))?;
    match paystack::fetch_refund(
        &app.http,
        &app.config.paystack_api_base,
        secret,
        refund_reference,
    )
    .await
    {
        Ok(Some(status)) => {
            let normalized = paystack::normalize_refund_status(&status);
            refunds::update_refund_status(&app.db, ballot_id, normalized, kind, now).await?;
            Ok(RefundRefresh::Updated)
        }
        Ok(None) => Ok(RefundRefresh::NotFound),
        Err(error) => Err(ServiceError::PaymentProvider(format!(
            "could not check refund status: {error}"
        ))),
    }
}

/// Operator-triggered status refresh for a receipt's refund.
pub async fn check_refund_for_receipt(
    app: &App,
    receipt_id: &str,
    now: i64,
) -> Result<String, ServiceError> {
    let Some((ballot_id, status)) = ballots::get_ballot_by_receipt(&app.db, receipt_id).await?
    else {
        return Err(ServiceError::NotFound("Receipt not found".into()));
    };
    let kind = if status == BallotStatus::Counted {
        RefundKind::Surplus
    } else {
        RefundKind::Full
    };
    let Some(record) = refunds::get_refund_record(&app.db, ballot_id).await? else {
        return Err(ServiceError::NotFound("Refund record not found".into()));
    };
    let Some(reference) = record.refund_reference else {
        return Err(ServiceError::NotFound("Refund reference not found".into()));
    };
    let secret = app
        .config
        .paystack_secret
        .as_deref()
        .ok_or_else(|| ServiceError::Config("Payment provider is not configured".into()))?;
    match paystack::fetch_refund(&app.http, &app.config.paystack_api_base, secret, &reference).await
    {
        Ok(Some(status)) => {
            let normalized = paystack::normalize_refund_status(&status);
            refunds::update_refund_status(&app.db, ballot_id, normalized, kind, now).await?;
            Ok(normalized.to_owned())
        }
        Ok(None) => Err(ServiceError::NotFound(
            "Paystack has no refund record for this reference yet".into(),
        )),
        Err(error) => Err(ServiceError::PaymentProvider(format!(
            "could not check refund status: {error}"
        ))),
    }
}

/// Retry a full refund from the console.
pub async fn retry_full_refund(
    app: &App,
    receipt_id: &str,
    now: i64,
) -> Result<RefundOutcome, ServiceError> {
    let Some((ballot_id, status)) = ballots::get_ballot_by_receipt(&app.db, receipt_id).await?
    else {
        return Err(ServiceError::NotFound("Receipt not found".into()));
    };
    if !matches!(
        status,
        BallotStatus::RefundPending | BallotStatus::RefundFailed
    ) {
        return Err(ServiceError::Conflict(
            "This receipt has no retryable refund".into(),
        ));
    }
    let outcome = request_refund(app, ballot_id, RefundKind::Full, now).await?;
    match outcome {
        RefundOutcome::NoClaim => Err(ServiceError::Conflict(
            "This receipt has no retryable refund".into(),
        )),
        RefundOutcome::InProgress => Err(ServiceError::Conflict(
            "A refund is already in progress".into(),
        )),
        other => Ok(other),
    }
}

/// Refund the surplus on a counted overpayment from the console.
pub async fn refund_surplus(
    app: &App,
    receipt_id: &str,
    now: i64,
) -> Result<RefundOutcome, ServiceError> {
    let Some((ballot_id, status)) = ballots::get_ballot_by_receipt(&app.db, receipt_id).await?
    else {
        return Err(ServiceError::NotFound("Receipt not found".into()));
    };
    if status != BallotStatus::Counted {
        return Err(ServiceError::Conflict(
            "Only a counted ballot can have a surplus refund".into(),
        ));
    }
    let outcome = request_refund(app, ballot_id, RefundKind::Surplus, now).await?;
    match outcome {
        RefundOutcome::NoClaim => Err(ServiceError::Conflict(
            "This receipt has no refundable surplus".into(),
        )),
        RefundOutcome::InProgress => Err(ServiceError::Conflict(
            "A refund is already in progress".into(),
        )),
        other => Ok(other),
    }
}

/// Handle a `refund.*` webhook event. Returns Ok(()) for unknown references so
/// Paystack stops retrying.
pub async fn handle_refund_webhook(
    app: &App,
    value: &Value,
    event_type: &str,
    now: i64,
) -> Result<(), ServiceError> {
    let reference = value
        .pointer("/data/transaction/reference")
        .and_then(Value::as_str)
        .or_else(|| value.pointer("/data/reference").and_then(Value::as_str))
        .unwrap_or("");
    let provider_status = value
        .pointer("/data/status")
        .and_then(Value::as_str)
        .unwrap_or("");
    let provider_id = value
        .pointer("/data/transaction/id")
        .map(Value::to_string)
        .unwrap_or_default();
    let event_key = sha256_hex(&format!("{event_type}:{reference}:{provider_id}"));
    if !ballots::record_webhook_event(&app.db, &event_key, event_type, now).await? {
        return Ok(());
    }
    let refund_reference = value
        .pointer("/data/reference")
        .and_then(Value::as_str)
        .unwrap_or("");
    let Some((ballot_id, kind)) =
        refunds::find_ballot_for_refund_webhook(&app.db, refund_reference, reference, &provider_id)
            .await?
    else {
        return Ok(());
    };
    let processed =
        event_type == "refund.processed" || provider_status.eq_ignore_ascii_case("processed");
    let failed = event_type == "refund.failed"
        || provider_status.eq_ignore_ascii_case("failed")
        || provider_status.eq_ignore_ascii_case("rejected");
    let normalized = if processed {
        "processed"
    } else if failed {
        "failed"
    } else if provider_status.eq_ignore_ascii_case("needs-attention")
        || provider_status.eq_ignore_ascii_case("needs_attention")
    {
        "needs_attention"
    } else if provider_status.eq_ignore_ascii_case("processing") {
        "processing"
    } else {
        "pending"
    };
    refunds::update_refund_status(&app.db, ballot_id, normalized, kind, now).await?;
    Ok(())
}

/// Re-issue refund requests that were committed but never reached the provider.
pub async fn sweep_unsent_refunds(app: &App, now: i64) -> Result<u64, ServiceError> {
    let ids = refunds::unsent_refunds(&app.db, now - 600, 25).await?;
    let mut sent = 0_u64;
    for ballot_id in ids {
        match request_refund(app, ballot_id, RefundKind::Full, now).await {
            Ok(RefundOutcome::Submitted | RefundOutcome::Processed) => sent += 1,
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, ballot_id, "re-issuing an unsent refund failed"),
        }
    }
    if sent > 0 {
        Metrics::add(&app.metrics.refunds_reissued, sent);
        tracing::error!(
            "operations alert: re-issued {sent} refund request(s) that never reached the provider"
        );
    }
    Ok(sent)
}

/// Refund queue for the admin console.
pub async fn refund_queue(app: &App) -> Result<Vec<RefundQueueRow>, ServiceError> {
    Ok(refunds::refund_queue(&app.db).await?)
}

/// Current time helper for callers that do not import core::time.
pub fn current_time() -> i64 {
    now_unix()
}
