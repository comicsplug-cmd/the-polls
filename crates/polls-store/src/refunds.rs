//! Refund claims, status updates, queue and payment lookup.

use polls_core::domain::BallotStatus;
use sqlx::{FromRow, SqlitePool};

use crate::error::StoreError;

#[derive(Debug, Clone)]
pub struct PaymentRefundRecord {
    pub ballot_id: i64,
    pub status: BallotStatus,
    pub actual_amount_kobo: Option<i64>,
    pub requested_amount_kobo: i64,
    pub provider_transaction_id: Option<String>,
    pub reference: String,
    pub refund_reference: Option<String>,
    pub refund_status: Option<String>,
    pub refund_amount_kobo: Option<i64>,
}

type RefundRecordRow = (
    i64,
    String,
    Option<i64>,
    i64,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<i64>,
);
type RefundClaimRow = (
    String,
    Option<i64>,
    i64,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
);
type PaymentLookupRow = (
    String,
    String,
    String,
    i64,
    i64,
    Option<i64>,
    Option<String>,
    Option<i64>,
    String,
);

pub async fn get_refund_record(
    pool: &SqlitePool,
    ballot_id: i64,
) -> Result<Option<PaymentRefundRecord>, StoreError> {
    let row: Option<RefundRecordRow> =
        sqlx::query_as(
            "SELECT b.id, b.status, p.actual_amount_kobo, p.requested_amount_kobo, p.provider_transaction_id, p.reference, p.refund_reference, p.refund_status, p.refund_amount_kobo \
             FROM ballots b JOIN payments p ON p.ballot_id=b.id WHERE b.id=?",
        )
        .bind(ballot_id)
        .fetch_optional(pool)
        .await?;
    Ok(row.and_then(
        |(
            ballot_id,
            status,
            actual,
            requested,
            provider_tx,
            reference,
            refund_reference,
            refund_status,
            refund_amount,
        )| {
            Some(PaymentRefundRecord {
                ballot_id,
                status: BallotStatus::parse(&status)?,
                actual_amount_kobo: actual,
                requested_amount_kobo: requested,
                provider_transaction_id: provider_tx,
                reference,
                refund_reference,
                refund_status,
                refund_amount_kobo: refund_amount,
            })
        },
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefundKind {
    /// Full refund for a ballot that must not count. Moves ballot to refunding.
    Full,
    /// Partial refund of the surplus on a counted ballot. Ballot stays counted.
    Surplus,
}

#[derive(Debug, Clone)]
pub struct RefundClaimData {
    pub refund_reference: String,
    pub provider_identifier: String,
    pub amount_kobo: i64,
    pub kind: RefundKind,
}

#[derive(Debug, Clone)]
pub enum RefundClaim {
    Claimed(RefundClaimData),
    AlreadyDone,
    InProgress,
    NoClaim,
}

/// Atomically claim the right to send a refund request to Paystack.
///
/// A second caller sees `InProgress` (or `NoClaim`), so two concurrent clicks
/// or a worker racing an operator can never issue two refunds.
pub async fn claim_refund(
    pool: &SqlitePool,
    ballot_id: i64,
    kind: RefundKind,
    new_reference: &str,
    now: i64,
) -> Result<RefundClaim, StoreError> {
    let mut tx = pool.begin().await?;
    let row: Option<RefundClaimRow> = sqlx::query_as(
        "SELECT b.status, p.actual_amount_kobo, p.requested_amount_kobo, p.provider_transaction_id, p.reference, p.refund_reference, p.refund_status \
         FROM ballots b JOIN payments p ON p.ballot_id=b.id WHERE b.id=?",
    )
    .bind(ballot_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((
        status_raw,
        actual,
        requested,
        provider_tx,
        reference,
        refund_reference,
        refund_status,
    )) = row
    else {
        return Ok(RefundClaim::NoClaim);
    };
    let status = BallotStatus::parse(&status_raw).unwrap_or(BallotStatus::Abandoned);

    if refund_status.as_deref() == Some("processed") {
        if kind == RefundKind::Full {
            sqlx::query("UPDATE ballots SET status='refunded' WHERE id=? AND status IN ('refunding','refund_pending','refund_failed')")
                .bind(ballot_id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
        }
        return Ok(RefundClaim::AlreadyDone);
    }
    if matches!(
        refund_status.as_deref(),
        Some("pending" | "processing" | "needs_attention")
    ) {
        return Ok(RefundClaim::InProgress);
    }
    if !matches!(refund_status.as_deref(), None | Some("failed" | "rejected")) {
        return Ok(RefundClaim::NoClaim);
    }

    let actual_amount = actual.unwrap_or(0);
    let amount_kobo = match kind {
        RefundKind::Full => {
            if !matches!(
                status,
                BallotStatus::RefundPending | BallotStatus::RefundFailed
            ) {
                return Ok(RefundClaim::NoClaim);
            }
            actual_amount
        }
        RefundKind::Surplus => {
            if status != BallotStatus::Counted {
                return Ok(RefundClaim::NoClaim);
            }
            let surplus = actual_amount - requested;
            if surplus <= 0 {
                return Ok(RefundClaim::NoClaim);
            }
            surplus
        }
    };
    if amount_kobo <= 0 {
        return Ok(RefundClaim::NoClaim);
    }

    let retry_with_new_reference = matches!(refund_status.as_deref(), Some("failed" | "rejected"));
    let reference_to_use = if retry_with_new_reference {
        new_reference.to_owned()
    } else {
        refund_reference.unwrap_or_else(|| new_reference.to_owned())
    };

    let updated = sqlx::query(
        "UPDATE payments SET refund_status='pending', refund_reference=?, refund_amount_kobo=?, refund_last_checked_at=NULL, updated_at=? \
         WHERE ballot_id=? AND (refund_status IS NULL OR refund_status IN ('failed','rejected'))",
    )
    .bind(&reference_to_use)
    .bind(amount_kobo)
    .bind(now)
    .bind(ballot_id)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() != 1 {
        tx.rollback().await?;
        return Ok(RefundClaim::InProgress);
    }
    if kind == RefundKind::Full {
        let moved = sqlx::query("UPDATE ballots SET status='refunding' WHERE id=? AND status IN ('refund_pending','refund_failed')")
            .bind(ballot_id)
            .execute(&mut *tx)
            .await?;
        if moved.rows_affected() != 1 {
            tx.rollback().await?;
            return Ok(RefundClaim::NoClaim);
        }
    }
    tx.commit().await?;
    Ok(RefundClaim::Claimed(RefundClaimData {
        refund_reference: reference_to_use,
        provider_identifier: provider_tx.unwrap_or(reference),
        amount_kobo,
        kind,
    }))
}

/// Apply a normalized provider refund status (`pending`, `processing`,
/// `processed`, `failed`, `needs_attention`) to the payment and, for full
/// refunds, the ballot.
pub async fn update_refund_status(
    pool: &SqlitePool,
    ballot_id: i64,
    normalized: &str,
    kind: RefundKind,
    now: i64,
) -> Result<(), StoreError> {
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE payments SET refund_status=?, refund_last_checked_at=?, updated_at=? WHERE ballot_id=?")
        .bind(normalized)
        .bind(now)
        .bind(now)
        .bind(ballot_id)
        .execute(&mut *tx)
        .await?;
    if kind == RefundKind::Full {
        let ballot_status = match normalized {
            "processed" => Some("refunded"),
            "failed" | "needs_attention" => Some("refund_failed"),
            _ => Some("refunding"),
        };
        if let Some(status) = ballot_status {
            sqlx::query("UPDATE ballots SET status=? WHERE id=? AND status IN ('refund_pending','refunding','refund_failed')")
                .bind(status)
                .bind(ballot_id)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Clone, FromRow)]
pub struct RefundQueueRow {
    pub receipt_id: String,
    pub election: String,
    pub status: String,
    pub actual_amount_kobo: Option<i64>,
    pub requested_amount_kobo: i64,
    pub refund_status: Option<String>,
    pub refund_reference: Option<String>,
    pub refund_amount_kobo: Option<i64>,
    pub channel: String,
}

pub async fn refund_queue(pool: &SqlitePool) -> Result<Vec<RefundQueueRow>, StoreError> {
    let rows = sqlx::query_as::<_, RefundQueueRow>(
        "SELECT b.receipt_id, e.title AS election, b.status, p.actual_amount_kobo, p.requested_amount_kobo, \
                p.refund_status, p.refund_reference, p.refund_amount_kobo, p.channel \
         FROM ballots b JOIN elections e ON e.id=b.election_id JOIN payments p ON p.ballot_id=b.id \
         WHERE b.status IN ('refund_pending','refunding','refund_failed') \
            OR p.refund_status IN ('pending','processing','needs_attention','failed') \
         ORDER BY b.created_at",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

#[derive(Debug, Clone)]
pub struct PaymentLookup {
    pub receipt_id: String,
    pub poll: String,
    pub status: String,
    pub base_amount_kobo: i64,
    pub requested_amount_kobo: i64,
    pub actual_amount_kobo: Option<i64>,
    pub surplus_kobo: Option<i64>,
    pub refund_status: Option<String>,
    pub refund_amount_kobo: Option<i64>,
    pub channel: String,
}

pub async fn lookup_payment(
    pool: &SqlitePool,
    reference: &str,
) -> Result<Option<PaymentLookup>, StoreError> {
    let row: Option<PaymentLookupRow> = sqlx::query_as(
        "SELECT b.receipt_id, e.title, b.status, p.base_amount_kobo, p.requested_amount_kobo, p.actual_amount_kobo, p.refund_status, p.refund_amount_kobo, p.channel \
         FROM payments p JOIN ballots b ON b.id=p.ballot_id JOIN elections e ON e.id=b.election_id WHERE p.reference=?",
    )
    .bind(reference)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(
        |(
            receipt_id,
            poll,
            status,
            base,
            requested,
            actual,
            refund_status,
            refund_amount,
            channel,
        )| {
            let surplus = match actual {
                Some(actual) if actual > requested => Some(actual - requested),
                _ => None,
            };
            PaymentLookup {
                receipt_id,
                poll,
                status,
                base_amount_kobo: base,
                requested_amount_kobo: requested,
                actual_amount_kobo: actual,
                surplus_kobo: surplus,
                refund_status,
                refund_amount_kobo: refund_amount,
                channel,
            }
        },
    ))
}

#[derive(Debug, Clone)]
pub struct RefundPollRow {
    pub ballot_id: i64,
    pub refund_reference: String,
    pub kind: RefundKind,
}

/// Refunds awaiting a provider status refresh.
pub async fn refunds_to_poll(
    pool: &SqlitePool,
    checked_before: i64,
    limit: i64,
) -> Result<Vec<RefundPollRow>, StoreError> {
    let rows: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT p.ballot_id, p.refund_reference, b.status \
         FROM payments p JOIN ballots b ON b.id=p.ballot_id \
         WHERE p.refund_reference IS NOT NULL AND p.refund_status IN ('pending','processing') \
           AND COALESCE(p.refund_last_checked_at, p.updated_at) <= ? \
         ORDER BY p.updated_at LIMIT ?",
    )
    .bind(checked_before)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(ballot_id, refund_reference, status)| {
            let status = BallotStatus::parse(&status)?;
            let kind = if status == BallotStatus::Counted {
                RefundKind::Surplus
            } else {
                RefundKind::Full
            };
            Some(RefundPollRow {
                ballot_id,
                refund_reference,
                kind,
            })
        })
        .collect())
}

/// Refunds that were committed but never reached Paystack (no refund reference).
pub async fn unsent_refunds(
    pool: &SqlitePool,
    older_than: i64,
    limit: i64,
) -> Result<Vec<i64>, StoreError> {
    let ids = sqlx::query_scalar(
        "SELECT b.id FROM ballots b JOIN payments p ON p.ballot_id=b.id \
         WHERE b.status='refund_pending' AND p.refund_reference IS NULL AND b.created_at <= ? \
         ORDER BY b.created_at LIMIT ?",
    )
    .bind(older_than)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(ids)
}

/// Resolve which ballot a refund webhook refers to, and whether the refund is
/// a full refund (ballot in refund states) or a surplus refund (ballot counted).
pub async fn find_ballot_for_refund_webhook(
    pool: &SqlitePool,
    refund_reference: &str,
    transaction_reference: &str,
    provider_id: &str,
) -> Result<Option<(i64, RefundKind)>, StoreError> {
    let row: Option<(i64, String)> = sqlx::query_as(
        "SELECT b.id, b.status FROM payments p JOIN ballots b ON b.id=p.ballot_id \
         WHERE p.refund_reference=? OR p.reference=? OR p.provider_transaction_id=? LIMIT 1",
    )
    .bind(refund_reference)
    .bind(transaction_reference)
    .bind(provider_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|(ballot_id, status)| {
        let status = BallotStatus::parse(&status)?;
        let kind = if status == BallotStatus::Counted {
            RefundKind::Surplus
        } else {
            RefundKind::Full
        };
        Some((ballot_id, kind))
    }))
}
