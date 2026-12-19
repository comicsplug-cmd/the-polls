//! Vote initialisation: validate the request, create a pending ballot and
//! payment, start the provider checkout, and return transfer instructions.
//! The web routes force the transfer channel; card-hosted checkout is retired.

use chrono::{DateTime, Utc};
use polls_core::config::DEFAULT_TERMS_VERSION;
use polls_core::crypto::hmac256_hex;
use polls_core::domain::{
    Channel, PollState, VoteInitRequest, new_payment_reference, new_receipt_id, poll_state,
    validate_location,
};
use polls_core::money::{BASE_AMOUNT_KOBO, transfer_gross_up};
use polls_core::time::{now_unix, parse_rfc3339};
use polls_store::ballots::{self, NewCheckout, TransferDetailsInput};
use polls_store::elections;
use serde::Serialize;
use serde_json::Value;

use crate::error::ServiceError;
use crate::paystack;
use crate::state::App;

#[derive(Debug, Clone, Serialize)]
pub struct TransferInstructions {
    pub amount_kobo: i64,
    pub bank: Option<String>,
    pub account_name: Option<String>,
    pub account_number: Option<String>,
    pub expires_at: Option<i64>,
    pub message: String,
}

#[derive(Debug, Clone)]
pub enum VoteInitOutcome {
    CardRedirect {
        receipt_id: String,
        url: String,
    },
    Transfer {
        receipt_id: String,
        instructions: TransferInstructions,
    },
}

pub async fn init_vote(
    app: &App,
    input: &VoteInitRequest,
    device_token: Option<&str>,
) -> Result<VoteInitOutcome, ServiceError> {
    let now = now_unix();
    let effective = app.effective_config().await;
    if !effective.payments_ready() {
        let message = if effective.demo_mode {
            "Test-mode checkout is not configured. Set a Paystack test secret, HMAC keys, and paid polling enabled."
        } else {
            "Paid polling is not enabled. This poll is still in preview."
        };
        return Err(ServiceError::Config(message.to_owned()));
    }
    let secret = effective
        .paystack_secret
        .as_deref()
        .ok_or_else(|| ServiceError::Config("Checkout is not configured".into()))?;
    if !input.accepted_terms || input.terms_version != DEFAULT_TERMS_VERSION {
        return Err(ServiceError::Validation(
            "Accept the current terms before continuing".into(),
        ));
    }
    validate_location(input.country_code.as_deref(), input.state_code.as_deref())
        .map_err(|msg| ServiceError::Validation(msg.to_owned()))?;

    let election = elections::get_election_by_slug(&app.db, &input.election)
        .await?
        .ok_or_else(|| ServiceError::NotFound("Poll not found".into()))?;
    if poll_state(&election, &effective, now) != PollState::Open {
        return Err(ServiceError::Conflict(
            "This poll is not accepting ballots".into(),
        ));
    }
    let party = input.candidate_party.trim().to_uppercase();
    let candidate_id = elections::find_candidate_id(&app.db, election.id, &party)
        .await?
        .ok_or_else(|| ServiceError::Validation("Choose a listed candidate".into()))?;

    let receipt_id = new_receipt_id();
    let reference = new_payment_reference();
    let expires_at = now + 3_600;
    let location = match (input.country_code.as_deref(), input.state_code.as_deref()) {
        (Some(country), Some(state)) => Some(format!("{country}:{state}")),
        (Some(country), None) => Some(country.to_owned()),
        _ => None,
    };
    let device_fingerprint = device_token
        .filter(|token| (16..=128).contains(&token.len()))
        .and_then(|token| {
            effective
                .device_hmac_key
                .as_deref()
                .map(|key| hmac256_hex(key, &format!("election:{}:{}", election.id, token)))
        });
    let requested = match input.channel {
        Channel::Transfer => transfer_gross_up(BASE_AMOUNT_KOBO),
        Channel::Card => BASE_AMOUNT_KOBO,
    };
    let transfer_expiry = matches!(input.channel, Channel::Transfer).then_some(expires_at);

    let ballot_id = ballots::create_checkout(
        &app.db,
        &NewCheckout {
            receipt_id: &receipt_id,
            reference: &reference,
            election_id: election.id,
            candidate_id,
            location: location.as_deref(),
            accepted_terms_version: DEFAULT_TERMS_VERSION,
            accepted_terms_at: now,
            device_fingerprint: device_fingerprint.as_deref(),
            channel: input.channel,
            base_amount_kobo: BASE_AMOUNT_KOBO,
            requested_amount_kobo: requested,
            transfer_expires_at: transfer_expiry,
            support_purge_at: now + 365 * 86_400,
            created_at: now,
        },
    )
    .await?;

    let email = format!("{reference}@{}", effective.synthetic_domain);
    let provider_result = match input.channel {
        Channel::Card => {
            let card_only = paystack::initialize_card(
                &app.http,
                &effective.paystack_api_base,
                secret,
                &email,
                &reference,
                BASE_AMOUNT_KOBO,
                &effective.callback_url(),
            )
            .await;
            match card_only {
                // A merchant account without the card channel active answers
                // "No active channel to process transaction". Rather than
                // failing checkout, retry without restricting channels so
                // Paystack's hosted page can offer whichever channels the
                // account has enabled (transfer, USSD, bank, ...). Settlement
                // accepts any hosted-checkout channel for these ballots.
                Err(paystack::PaystackError::Rejected(message))
                    if message.to_ascii_lowercase().contains("no active channel") =>
                {
                    tracing::warn!(
                        "card channel is not active on the Paystack account; retrying hosted checkout with all active channels"
                    );
                    paystack::initialize_hosted(
                        &app.http,
                        &effective.paystack_api_base,
                        secret,
                        &email,
                        &reference,
                        BASE_AMOUNT_KOBO,
                        &effective.callback_url(),
                    )
                    .await
                }
                other => other,
            }
        }
        Channel::Transfer => {
            let expires_rfc3339 = DateTime::<Utc>::from_timestamp(expires_at, 0)
                .map(|dt| dt.to_rfc3339())
                .unwrap_or_else(|| "1970-01-01T00:00:00Z".into());
            paystack::charge_transfer(
                &app.http,
                &effective.paystack_api_base,
                secret,
                &email,
                &reference,
                requested,
                &expires_rfc3339,
            )
            .await
        }
    };
    let data = match provider_result {
        Ok(data) => data,
        Err(error) => {
            tracing::warn!(%error, "payment provider could not start checkout");
            let _ = ballots::mark_checkout_abandoned(&app.db, ballot_id).await;
            return Err(ServiceError::PaymentProvider(
                "Paystack could not start this payment. No ballot was counted.".into(),
            ));
        }
    };
    if data.reference.as_deref() != Some(reference.as_str()) {
        let _ = ballots::mark_checkout_abandoned(&app.db, ballot_id).await;
        return Err(ServiceError::PaymentProvider(
            "Payment provider returned an invalid checkout response".into(),
        ));
    }

    match input.channel {
        Channel::Card => {
            let Some(url) = data
                .authorization_url
                .filter(|url| url.starts_with("https://checkout.paystack.com/"))
            else {
                let _ = ballots::mark_checkout_abandoned(&app.db, ballot_id).await;
                return Err(ServiceError::PaymentProvider(
                    "Payment provider returned an invalid checkout URL".into(),
                ));
            };
            Ok(VoteInitOutcome::CardRedirect { receipt_id, url })
        }
        Channel::Transfer => {
            let bank = data
                .bank
                .as_ref()
                .and_then(|value: &Value| value.get("name").or_else(|| value.get("bank_name")))
                .and_then(Value::as_str)
                .map(str::to_owned);
            let provider_expiry = data
                .expires_at
                .as_deref()
                .or(data.account_expires_at.as_deref())
                .and_then(parse_rfc3339)
                .or_else(|| {
                    data.bank
                        .as_ref()
                        .and_then(|value| value.get("account_expires_at"))
                        .and_then(Value::as_str)
                        .and_then(parse_rfc3339)
                });
            let effective_expiry = match provider_expiry {
                Some(provider) => Some(provider.min(expires_at)),
                None => Some(expires_at),
            };
            ballots::update_transfer_details(
                &app.db,
                &reference,
                &TransferDetailsInput {
                    bank: bank.as_deref(),
                    account_name: data.account_name.as_deref(),
                    account_number: data.account_number.as_deref(),
                    expires_at: effective_expiry,
                },
            )
            .await?;
            let message = data.display_text.unwrap_or_else(|| {
                "Transfer the exact amount to this temporary account before it expires.".into()
            });
            Ok(VoteInitOutcome::Transfer {
                receipt_id,
                instructions: TransferInstructions {
                    amount_kobo: requested,
                    bank,
                    account_name: data.account_name,
                    account_number: data.account_number,
                    expires_at: effective_expiry,
                    message,
                },
            })
        }
    }
}

/// Estimated fee in kobo for a transfer (kept here so the UI can show it before
/// a checkout exists).
pub fn transfer_fee_kobo() -> i64 {
    transfer_gross_up(BASE_AMOUNT_KOBO) - BASE_AMOUNT_KOBO
}
