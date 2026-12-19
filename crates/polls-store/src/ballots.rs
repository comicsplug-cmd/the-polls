//! Ballots, payments, checkout creation, receipts and settlement transitions.

use polls_core::domain::{BallotStatus, Channel};
use sqlx::{FromRow, SqlitePool};

use crate::error::StoreError;

pub struct NewCheckout<'a> {
    pub receipt_id: &'a str,
    pub reference: &'a str,
    pub election_id: i64,
    pub candidate_id: i64,
    pub location: Option<&'a str>,
    pub accepted_terms_version: &'a str,
    pub accepted_terms_at: i64,
    pub device_fingerprint: Option<&'a str>,
    pub channel: Channel,
    pub base_amount_kobo: i64,
    pub requested_amount_kobo: i64,
    pub transfer_expires_at: Option<i64>,
    pub support_purge_at: i64,
    pub created_at: i64,
}

/// Insert a pending ballot and its payment row atomically.
pub async fn create_checkout(
    pool: &SqlitePool,
    input: &NewCheckout<'_>,
) -> Result<i64, StoreError> {
    let mut tx = pool.begin().await?;
    let ballot = sqlx::query(
        "INSERT INTO ballots(receipt_id,election_id,candidate_id,location,status,accepted_terms_version,accepted_terms_at,device_fingerprint,created_at) \
         VALUES(?,?,?,?,'pending',?,?,?,?)",
    )
    .bind(input.receipt_id)
    .bind(input.election_id)
    .bind(input.candidate_id)
    .bind(input.location)
    .bind(input.accepted_terms_version)
    .bind(input.accepted_terms_at)
    .bind(input.device_fingerprint)
    .bind(input.created_at)
    .execute(&mut *tx)
    .await?;
    let ballot_id = ballot.last_insert_rowid();
    sqlx::query(
        "INSERT INTO payments(ballot_id,reference,base_amount_kobo,requested_amount_kobo,channel,transfer_expires_at,support_purge_at,created_at,updated_at) \
         VALUES(?,?,?,?,?,?,?,?,?)",
    )
    .bind(ballot_id)
    .bind(input.reference)
    .bind(input.base_amount_kobo)
    .bind(input.requested_amount_kobo)
    .bind(input.channel.as_str())
    .bind(input.transfer_expires_at)
    .bind(input.support_purge_at)
    .bind(input.created_at)
    .bind(input.created_at)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(ballot_id)
}

pub async fn mark_checkout_abandoned(pool: &SqlitePool, ballot_id: i64) -> Result<(), StoreError> {
    sqlx::query("UPDATE ballots SET status='abandoned' WHERE id=? AND status='pending'")
        .bind(ballot_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub struct TransferDetailsInput<'a> {
    pub bank: Option<&'a str>,
    pub account_name: Option<&'a str>,
    pub account_number: Option<&'a str>,
    pub expires_at: Option<i64>,
}

pub async fn update_transfer_details(
    pool: &SqlitePool,
    reference: &str,
    details: &TransferDetailsInput<'_>,
) -> Result<(), StoreError> {
    sqlx::query(
        "UPDATE payments SET transfer_bank=?, transfer_account_name=?, transfer_account_number=?, transfer_expires_at=COALESCE(?, transfer_expires_at) WHERE reference=?",
    )
    .bind(details.bank)
    .bind(details.account_name)
    .bind(details.account_number)
    .bind(details.expires_at)
    .bind(reference)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_transfer_expiry(
    pool: &SqlitePool,
    reference: &str,
    expires_at: i64,
) -> Result<(), StoreError> {
    sqlx::query("UPDATE payments SET transfer_expires_at=? WHERE reference=?")
        .bind(expires_at)
        .bind(reference)
        .execute(pool)
        .await?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct ReceiptRecord {
    pub receipt_id: String,
    pub vote_code: Option<String>,
    pub poll: String,
    pub status: BallotStatus,
    pub created_at: i64,
    pub counted_at: Option<i64>,
    pub channel: Option<Channel>,
    pub requested_amount_kobo: i64,
    pub transfer_bank: Option<String>,
    pub transfer_account_name: Option<String>,
    pub transfer_account_number: Option<String>,
    pub transfer_expires_at: Option<i64>,
}

pub async fn find_receipt(
    pool: &SqlitePool,
    lookup: &str,
) -> Result<Option<ReceiptRecord>, StoreError> {
    #[derive(FromRow)]
    struct Row {
        receipt_id: String,
        vote_code: Option<String>,
        title: String,
        status: String,
        created_at: i64,
        counted_at: Option<i64>,
        channel: Option<String>,
        requested_amount_kobo: i64,
        transfer_bank: Option<String>,
        transfer_account_name: Option<String>,
        transfer_account_number: Option<String>,
        transfer_expires_at: Option<i64>,
    }
    let row = sqlx::query_as::<_, Row>(
        "SELECT b.receipt_id, b.vote_code, e.title, b.status, b.created_at, b.counted_at, \
                p.channel, COALESCE(p.requested_amount_kobo, 0) AS requested_amount_kobo, \
                p.transfer_bank, p.transfer_account_name, p.transfer_account_number, p.transfer_expires_at \
         FROM ballots b JOIN elections e ON e.id=b.election_id \
         LEFT JOIN payments p ON p.ballot_id=b.id \
         WHERE b.receipt_id=? OR b.vote_code=?",
    )
    .bind(lookup)
    .bind(lookup)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| ReceiptRecord {
        receipt_id: r.receipt_id,
        vote_code: r.vote_code,
        poll: r.title,
        status: BallotStatus::parse(&r.status).unwrap_or(BallotStatus::Pending),
        created_at: r.created_at,
        counted_at: r.counted_at,
        channel: r.channel.as_deref().and_then(|c| c.parse().ok()),
        requested_amount_kobo: r.requested_amount_kobo,
        transfer_bank: r.transfer_bank,
        transfer_account_name: r.transfer_account_name,
        transfer_account_number: r.transfer_account_number,
        transfer_expires_at: r.transfer_expires_at,
    }))
}

pub async fn receipt_id_for_reference(
    pool: &SqlitePool,
    reference: &str,
) -> Result<Option<String>, StoreError> {
    let id = sqlx::query_scalar(
        "SELECT b.receipt_id FROM payments p JOIN ballots b ON b.id=p.ballot_id WHERE p.reference=?",
    )
    .bind(reference)
    .fetch_optional(pool)
    .await?;
    Ok(id)
}

#[derive(Debug, Clone)]
pub struct SettlementRecord {
    pub ballot_id: i64,
    pub election_id: i64,
    pub status: BallotStatus,
    pub base_amount_kobo: i64,
    pub requested_amount_kobo: i64,
    pub channel: Channel,
    pub transfer_expires_at: Option<i64>,
    pub created_at: i64,
}

type SettlementRow = (i64, i64, String, i64, i64, String, Option<i64>, i64);

pub async fn get_settlement_record(
    pool: &SqlitePool,
    reference: &str,
) -> Result<Option<SettlementRecord>, StoreError> {
    let row: Option<SettlementRow> = sqlx::query_as(
        "SELECT b.id, b.election_id, b.status, p.base_amount_kobo, p.requested_amount_kobo, p.channel, p.transfer_expires_at, b.created_at \
         FROM payments p JOIN ballots b ON b.id=p.ballot_id WHERE p.reference=?",
    )
    .bind(reference)
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(
        |(
            ballot_id,
            election_id,
            status,
            base,
            requested,
            channel,
            transfer_expires_at,
            created_at,
        )| {
            Some(SettlementRecord {
                ballot_id,
                election_id,
                status: BallotStatus::parse(&status)?,
                base_amount_kobo: base,
                requested_amount_kobo: requested,
                channel: channel.parse().ok()?,
                transfer_expires_at,
                created_at,
            })
        },
    ))
}

/// Take exclusive ownership of verification. A stale claim (crashed worker)
/// becomes reclaimable after `reclaim_before` (now - 120s).
pub async fn claim_for_verify(
    pool: &SqlitePool,
    ballot_id: i64,
    claim_id: &str,
    now: i64,
    reclaim_before: i64,
) -> Result<bool, StoreError> {
    let result = sqlx::query(
        "UPDATE ballots SET status='verifying', verify_claim_id=?, verify_claim_at=?, verify_attempts=verify_attempts+1 \
         WHERE id=? AND (status='pending' OR (status IN ('verifying','abandoned') AND (verify_claim_at IS NULL OR verify_claim_at <= ?)))",
    )
    .bind(claim_id)
    .bind(now)
    .bind(ballot_id)
    .bind(reclaim_before)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Release a claim after a transient provider failure, restoring `restore` so
/// reconciliation can retry without leaving the ballot stuck in `verifying`.
pub async fn release_verify_claim(
    pool: &SqlitePool,
    ballot_id: i64,
    claim_id: &str,
    restore: BallotStatus,
) -> Result<bool, StoreError> {
    let result = sqlx::query(
        "UPDATE ballots SET status=?, verify_claim_id=NULL, verify_claim_at=NULL WHERE id=? AND status='verifying' AND verify_claim_id=?",
    )
    .bind(restore.as_str())
    .bind(ballot_id)
    .bind(claim_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn abandon_from_verify(
    pool: &SqlitePool,
    ballot_id: i64,
    claim_id: &str,
) -> Result<bool, StoreError> {
    let result = sqlx::query(
        "UPDATE ballots SET status='abandoned', verify_claim_id=NULL, verify_claim_at=NULL WHERE id=? AND status='verifying' AND verify_claim_id=?",
    )
    .bind(ballot_id)
    .bind(claim_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub struct SettlementInput {
    pub ballot_id: i64,
    pub claim_id: String,
    pub now: i64,
    pub provider_transaction_id: i64,
    pub paid_at: Option<i64>,
    pub actual_amount_kobo: i64,
    pub fee_kobo: Option<i64>,
    pub authorization_hash: Option<String>,
    /// Precomputed code used only when the ballot counts.
    pub vote_code: Option<String>,
    /// Whether timing, currency, channel and amount checks all passed.
    pub base_ok: bool,
    /// `(election_id, card_fingerprint)` to lock when `base_ok`.
    pub card_lock: Option<(i64, String)>,
    /// Webhook event `(key, type)` to deduplicate in the same transaction.
    pub event: Option<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplySettlement {
    Counted,
    RefundPending,
    DuplicateEvent,
    ClaimLost,
}

/// Apply the settlement outcome atomically: dedupe the webhook event, take the
/// card lock only for a payment that can count, update the payment, and move
/// the ballot from `verifying` to `counted` or `refund_pending`.
pub async fn apply_settlement(
    pool: &SqlitePool,
    input: &SettlementInput,
) -> Result<ApplySettlement, StoreError> {
    let mut tx = pool.begin().await?;
    if let Some((key, event_type)) = &input.event {
        let inserted = sqlx::query(
            "INSERT OR IGNORE INTO webhook_events(event_key,event_type,received_at) VALUES(?,?,?)",
        )
        .bind(key)
        .bind(event_type)
        .bind(input.now)
        .execute(&mut *tx)
        .await?;
        if inserted.rows_affected() == 0 {
            return Ok(ApplySettlement::DuplicateEvent);
        }
    }

    let mut duplicate_card = false;
    if input.base_ok
        && let Some((election_id, fingerprint)) = &input.card_lock
    {
        let inserted = sqlx::query(
            "INSERT OR IGNORE INTO card_locks(election_id,card_fingerprint,ballot_id,created_at) VALUES(?,?,?,?)",
        )
        .bind(election_id)
        .bind(fingerprint)
        .bind(input.ballot_id)
        .bind(input.now)
        .execute(&mut *tx)
        .await?;
        duplicate_card = inserted.rows_affected() == 0;
    }
    let counted = input.base_ok && !duplicate_card;

    sqlx::query(
        "UPDATE payments SET actual_amount_kobo=?, fee_kobo=?, provider_transaction_id=?, paid_at=?, authorization_hash=?, updated_at=? WHERE ballot_id=?",
    )
    .bind(input.actual_amount_kobo)
    .bind(input.fee_kobo)
    .bind(input.provider_transaction_id)
    .bind(input.paid_at)
    .bind(&input.authorization_hash)
    .bind(input.now)
    .bind(input.ballot_id)
    .execute(&mut *tx)
    .await?;

    let status = if counted {
        BallotStatus::Counted
    } else {
        BallotStatus::RefundPending
    };
    let counted_at = counted.then_some(input.now);
    let vote_code = if counted {
        input.vote_code.as_deref()
    } else {
        None
    };
    let applied = sqlx::query(
        "UPDATE ballots SET status=?, counted_at=?, vote_code=?, verify_claim_id=NULL, verify_claim_at=NULL, verify_attempts=0 \
         WHERE id=? AND status='verifying' AND verify_claim_id=?",
    )
    .bind(status.as_str())
    .bind(counted_at)
    .bind(vote_code)
    .bind(input.ballot_id)
    .bind(&input.claim_id)
    .execute(&mut *tx)
    .await?;
    if applied.rows_affected() != 1 {
        tx.rollback().await?;
        return Ok(ApplySettlement::ClaimLost);
    }
    tx.commit().await?;
    Ok(if counted {
        ApplySettlement::Counted
    } else {
        ApplySettlement::RefundPending
    })
}

/// Mark a ballot abandoned when Paystack reports a failed/abandoned/reversed
/// transaction, or when a transfer is rejected by webhook.
pub async fn abandon_by_reference(pool: &SqlitePool, reference: &str) -> Result<u64, StoreError> {
    let result = sqlx::query(
        "UPDATE ballots SET status='abandoned', verify_claim_id=NULL, verify_claim_at=NULL \
         WHERE id=(SELECT ballot_id FROM payments WHERE reference=?) AND status IN ('pending','verifying')",
    )
    .bind(reference)
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

pub struct PendingPaymentRow {
    pub reference: String,
    pub ballot_id: i64,
    pub status: BallotStatus,
    pub created_at: i64,
    pub transfer_expires_at: Option<i64>,
}

/// Pending/verifying payments old enough to re-check, including expired ones
/// so the worker can abandon them.
pub async fn pending_for_reconciliation(
    pool: &SqlitePool,
    older_than: i64,
) -> Result<Vec<PendingPaymentRow>, StoreError> {
    let rows: Vec<(String, i64, String, i64, Option<i64>)> = sqlx::query_as(
        "SELECT p.reference, b.id, b.status, b.created_at, p.transfer_expires_at \
         FROM payments p JOIN ballots b ON b.id=p.ballot_id \
         WHERE b.status IN ('pending','verifying') AND b.created_at <= ? \
         ORDER BY b.created_at LIMIT 50",
    )
    .bind(older_than)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(
            |(reference, ballot_id, status, created_at, transfer_expires_at)| {
                Some(PendingPaymentRow {
                    reference,
                    ballot_id,
                    status: BallotStatus::parse(&status)?,
                    created_at,
                    transfer_expires_at,
                })
            },
        )
        .collect())
}

/// Abandon pending or stale-verifying ballots whose checkout expired: card
/// checkouts expire after one hour; transfers expire at their account expiry.
pub async fn expire_stale_ballots(
    pool: &SqlitePool,
    now: i64,
    card_expiry_seconds: i64,
) -> Result<u64, StoreError> {
    let card_cutoff = now - card_expiry_seconds;
    let stale_claim_before = now - 120;
    let result = sqlx::query(
        "UPDATE ballots SET status='abandoned', verify_claim_id=NULL, verify_claim_at=NULL \
         WHERE (status='pending' OR (status='verifying' AND (verify_claim_at IS NULL OR verify_claim_at <= ?))) \
           AND created_at <= ? \
           AND NOT EXISTS (SELECT 1 FROM payments p WHERE p.ballot_id=ballots.id AND p.transfer_expires_at IS NOT NULL AND p.transfer_expires_at > ?)",
    )
    .bind(stale_claim_before)
    .bind(card_cutoff)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

/// `(stuck_payments, refunds_needing_attention)` for health checks.
pub async fn health_counts(pool: &SqlitePool, now: i64) -> Result<(i64, i64), StoreError> {
    let stuck: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM ballots WHERE status IN ('pending','verifying') AND created_at <= ?",
    )
    .bind(now - 900)
    .fetch_one(pool)
    .await?;
    let attention: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ballots WHERE status='refund_failed'")
            .fetch_one(pool)
            .await?;
    Ok((stuck, attention))
}

/// Record a webhook event key. Returns true when this is the first time the
/// event was seen (caller should process it), false for a duplicate.
pub async fn record_webhook_event(
    pool: &SqlitePool,
    event_key: &str,
    event_type: &str,
    now: i64,
) -> Result<bool, StoreError> {
    let inserted = sqlx::query(
        "INSERT OR IGNORE INTO webhook_events(event_key,event_type,received_at) VALUES(?,?,?)",
    )
    .bind(event_key)
    .bind(event_type)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(inserted.rows_affected() == 1)
}

/// Deduplicate and apply a `bank.transfer.rejected` webhook atomically.
pub async fn handle_transfer_rejected(
    pool: &SqlitePool,
    event_key: &str,
    event_type: &str,
    reference: &str,
    now: i64,
) -> Result<(), StoreError> {
    let mut tx = pool.begin().await?;
    let inserted = sqlx::query(
        "INSERT OR IGNORE INTO webhook_events(event_key,event_type,received_at) VALUES(?,?,?)",
    )
    .bind(event_key)
    .bind(event_type)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() == 1 {
        sqlx::query(
            "UPDATE ballots SET status='abandoned', verify_claim_id=NULL, verify_claim_at=NULL \
             WHERE id=(SELECT ballot_id FROM payments WHERE reference=?) AND status IN ('pending','verifying')",
        )
        .bind(reference)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Resolve a receipt id to its ballot id and current status.
pub async fn get_ballot_by_receipt(
    pool: &SqlitePool,
    receipt_id: &str,
) -> Result<Option<(i64, BallotStatus)>, StoreError> {
    let row: Option<(i64, String)> =
        sqlx::query_as("SELECT id, status FROM ballots WHERE receipt_id=?")
            .bind(receipt_id)
            .fetch_optional(pool)
            .await?;
    Ok(row.and_then(|(id, status)| Some((id, BallotStatus::parse(&status)?))))
}
