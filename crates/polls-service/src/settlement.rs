//! Settlement: verify a payment with Paystack, then atomically count the
//! ballot or mark it for refund inside one SQLite transaction.

use polls_core::crypto::{hmac256_hex, random_hex};
use polls_core::domain::{BallotStatus, Channel, vote_code_for};
use polls_core::time::{now_unix, parse_rfc3339};
use polls_store::ballots::{self, ApplySettlement, SettlementInput};
use polls_store::elections;
use polls_store::refunds::RefundKind;

use crate::error::ServiceError;
use crate::metrics::Metrics;
use crate::paystack;
use crate::refunds::request_refund;
use crate::state::App;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettlementResult {
    Counted,
    RefundRequired,
    NoChange,
    DuplicateEvent,
}

/// Whether the channel Paystack reports is acceptable for the checkout the
/// payer used. Hosted checkout ("card") falls back to all channels the
/// merchant account has active when the card channel is unavailable, so it
/// accepts any channel Paystack's hosted page can produce. The temporary
/// transfer account is restricted to bank transfers.
pub(crate) fn channel_matches(ballot: Channel, provider_channel: &str) -> bool {
    match ballot {
        Channel::Card => matches!(
            provider_channel,
            "card"
                | "bank"
                | "bank_transfer"
                | "ussd"
                | "qr"
                | "mobile_money"
                | "eft"
                | "apple_pay"
                | "capitec_pay"
                | "payattitude"
        ),
        Channel::Transfer => matches!(provider_channel, "bank" | "bank_transfer"),
    }
}

pub async fn settle_reference(
    app: &App,
    reference: &str,
    event: Option<(String, String)>,
) -> Result<SettlementResult, ServiceError> {
    let now = now_unix();
    let effective = app.effective_config().await;
    let secret = effective
        .paystack_secret
        .as_deref()
        .ok_or_else(|| ServiceError::Config("Payment provider is not configured".into()))?;
    let Some(record) = ballots::get_settlement_record(&app.db, reference).await? else {
        return Ok(SettlementResult::NoChange);
    };
    if record.status.is_terminal() {
        return Ok(SettlementResult::NoChange);
    }

    let claim_id = format!("vc_{}", random_hex::<16>());
    if !ballots::claim_for_verify(&app.db, record.ballot_id, &claim_id, now, now - 120).await? {
        return Ok(SettlementResult::NoChange);
    }

    let tx = match paystack::verify_transaction(
        &app.http,
        &effective.paystack_api_base,
        secret,
        reference,
    )
    .await
    {
        Ok(tx) => tx,
        Err(error) => {
            tracing::warn!(%error, "provider verification failed; releasing claim");
            let _ = ballots::release_verify_claim(
                &app.db,
                record.ballot_id,
                &claim_id,
                BallotStatus::Pending,
            )
            .await;
            return Err(ServiceError::PaymentProvider(
                "Could not verify the payment with the provider".into(),
            ));
        }
    };
    if tx.reference != reference {
        let _ = ballots::release_verify_claim(
            &app.db,
            record.ballot_id,
            &claim_id,
            BallotStatus::Pending,
        )
        .await;
        return Err(ServiceError::PaymentProvider(
            "Provider returned a different payment reference".into(),
        ));
    }

    let paid_success = tx.status.eq_ignore_ascii_case("success");
    if !paid_success {
        let status = tx.status.to_ascii_lowercase();
        if matches!(status.as_str(), "failed" | "abandoned" | "reversed") {
            ballots::abandon_from_verify(&app.db, record.ballot_id, &claim_id).await?;
        } else {
            // Non-terminal provider status (pending/ongoing/queued): release
            // the claim so reconciliation can retry or expire the checkout.
            ballots::release_verify_claim(
                &app.db,
                record.ballot_id,
                &claim_id,
                BallotStatus::Pending,
            )
            .await?;
        }
        return Ok(SettlementResult::NoChange);
    }

    let Some(election) = elections::get_election_by_id(&app.db, record.election_id).await? else {
        let _ = ballots::release_verify_claim(
            &app.db,
            record.ballot_id,
            &claim_id,
            BallotStatus::Pending,
        )
        .await;
        return Err(ServiceError::Internal(
            "Poll record missing for payment".into(),
        ));
    };

    let actual_amount = tx.amount;
    let currency_ok = tx
        .currency
        .as_deref()
        .unwrap_or("")
        .eq_ignore_ascii_case("NGN");
    let tx_channel = tx.channel.as_deref().unwrap_or("").to_ascii_lowercase();
    let channel_ok = channel_matches(record.channel, &tx_channel);
    let amount_ok =
        actual_amount >= record.base_amount_kobo && actual_amount >= record.requested_amount_kobo;
    let paid_at_unix = tx.paid_at.as_deref().and_then(parse_rfc3339);
    // Demo mode only bypasses timing when a test key is configured; a console
    // toggle can never disable the cutoff for a live payment.
    let on_time = effective.demo_active()
        || paid_at_unix
            .map(|p| {
                (effective.open_polls_now || p >= election.open_at)
                    && p <= election.close_at
                    && election.force_closed_at.map(|f| p <= f).unwrap_or(true)
                    && record.transfer_expires_at.map(|t| p <= t).unwrap_or(true)
            })
            .unwrap_or(false);
    let base_ok = paid_success && on_time && currency_ok && channel_ok && amount_ok;

    let card_hash = if record.channel == Channel::Card {
        tx.authorization
            .as_ref()
            .and_then(|auth| auth.signature.as_ref())
            .and_then(|signature| {
                effective.card_fingerprint_hmac_key.as_deref().map(|key| {
                    hmac256_hex(key, &format!("card:{}:{}", record.election_id, signature))
                })
            })
    } else {
        None
    };
    let card_lock = if base_ok {
        card_hash.clone().map(|hash| (record.election_id, hash))
    } else {
        None
    };
    let vote_code = if base_ok {
        effective.vote_code_hmac_key.as_deref().map(|key| {
            vote_code_for(
                key,
                record.election_id,
                election.close_at,
                &tx.id.to_string(),
            )
        })
    } else {
        None
    };

    let input = SettlementInput {
        ballot_id: record.ballot_id,
        claim_id: claim_id.clone(),
        now,
        provider_transaction_id: tx.id,
        paid_at: paid_at_unix,
        actual_amount_kobo: actual_amount,
        fee_kobo: tx.fees,
        authorization_hash: card_hash,
        vote_code,
        base_ok,
        card_lock,
        event,
    };

    match ballots::apply_settlement(&app.db, &input).await? {
        ApplySettlement::Counted => {
            Metrics::inc(&app.metrics.ballots_counted);
            Ok(SettlementResult::Counted)
        }
        ApplySettlement::RefundPending => {
            Metrics::inc(&app.metrics.refunds_requested);
            if let Err(error) = request_refund(app, record.ballot_id, RefundKind::Full, now).await {
                tracing::warn!(%error, "automatic refund request needs follow-up");
            }
            Ok(SettlementResult::RefundRequired)
        }
        ApplySettlement::DuplicateEvent => {
            let _ = ballots::release_verify_claim(
                &app.db,
                record.ballot_id,
                &claim_id,
                BallotStatus::Pending,
            )
            .await;
            Ok(SettlementResult::DuplicateEvent)
        }
        ApplySettlement::ClaimLost => Ok(SettlementResult::NoChange),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosted_checkout_accepts_active_paystack_channels() {
        assert!(channel_matches(Channel::Card, "card"));
        assert!(channel_matches(Channel::Card, "bank_transfer"));
        assert!(channel_matches(Channel::Card, "ussd"));
        assert!(!channel_matches(Channel::Card, ""));
        assert!(channel_matches(Channel::Transfer, "bank"));
        assert!(channel_matches(Channel::Transfer, "bank_transfer"));
        assert!(!channel_matches(Channel::Transfer, "card"));
    }
}
