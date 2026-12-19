use polls_core::config::DEFAULT_TERMS_VERSION;
use polls_core::crypto::hmac256_hex;
use polls_core::domain::{
    Channel, PollState, VoteInitRequest, new_payment_reference, new_receipt_id, poll_state,
    validate_location,
};
use polls_core::money::BASE_AMOUNT_KOBO;
use polls_core::time::now_unix;
use polls_store::ballots::{self, NewCheckout};
use polls_store::elections;

use crate::error::ServiceError;
use crate::paystack;
use crate::state::App;

#[derive(Debug, Clone)]
pub struct VoteInitOutcome {
    pub receipt_id: String,
    pub url: String,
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

    let channel = Channel::Card;
    let requested = BASE_AMOUNT_KOBO;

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
            channel,
            base_amount_kobo: BASE_AMOUNT_KOBO,
            requested_amount_kobo: requested,
            transfer_expires_at: None,
            support_purge_at: now + 365 * 86_400,
            created_at: now,
        },
    )
    .await?;

    let email = format!("{reference}@{}", effective.synthetic_domain);
    let provider_result = paystack::initialize_hosted(
        &app.http,
        &effective.paystack_api_base,
        secret,
        &email,
        &reference,
        BASE_AMOUNT_KOBO,
        &effective.callback_url(),
    )
    .await;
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

    let Some(url) = data
        .authorization_url
        .filter(|url| url.starts_with("https://checkout.paystack.com/"))
    else {
        let _ = ballots::mark_checkout_abandoned(&app.db, ballot_id).await;
        return Err(ServiceError::PaymentProvider(
            "Payment provider returned an invalid checkout URL".into(),
        ));
    };
    Ok(VoteInitOutcome { receipt_id, url })
}
