use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use polls_core::config::{Config, DEFAULT_TERMS_VERSION};
use polls_core::domain::{Channel, Election, PollState, poll_state, public_status};
use polls_core::money::BASE_AMOUNT_KOBO;
use polls_core::time::now_unix;
use polls_service::App;
use polls_store::{StoreError, ballots, elections, tallies};
use serde_json::{Value, json};

use crate::http::{api_error, api_json, api_service_error, internal_error};
use crate::state::WebState;

pub fn state_key(state: PollState) -> &'static str {
    match state {
        PollState::Open => "open",
        PollState::Scheduled => "scheduled",
        PollState::Closed => "closed",
        PollState::ForceClosed => "force_closed",
        PollState::RosterPending => "roster_pending",
        PollState::Excluded => "excluded",
        PollState::CheckoutLocked => "checkout_locked",
    }
}

async fn election_value(
    app: &App,
    election: &Election,
    effective: &Config,
    now: i64,
) -> Result<Value, StoreError> {
    let candidates = elections::list_candidates(&app.db, election.id).await?;
    let state = poll_state(election, effective, now);
    Ok(json!({
        "slug": election.slug,
        "title": election.title,
        "region": election.region,
        "election_date": election.election_date,
        "open_at": election.open_at,
        "close_at": election.close_at,
        "included": election.included,
        "roster_status": election.roster_status.as_str(),
        "source_url": election.source_url,
        "source_label": election.source_label,
        "is_open": state.is_open(),
        "state": state_key(state),
        "demo_mode": effective.demo_active(),
        "candidates": candidates,
    }))
}

pub async fn health(State(state): State<WebState>) -> Response {
    let app = &state.app;
    if let Err(error) = polls_store::ping(&app.db).await {
        tracing::error!(%error, "health: database unavailable");
        return api_json(
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "ok": false, "error": "Database unavailable" }),
        );
    }
    let now = now_unix();
    let (stuck, attention) = match ballots::health_counts(&app.db, now).await {
        Ok(counts) => counts,
        Err(error) => {
            tracing::error!(%error, "health: counts unavailable");
            return api_json(
                StatusCode::SERVICE_UNAVAILABLE,
                json!({ "ok": false, "error": "Database unavailable" }),
            );
        }
    };
    let mut reasons = Vec::new();
    if stuck > 0 {
        reasons.push("stuck_payments");
    }
    if attention > 0 {
        reasons.push("refunds_needing_attention");
    }
    api_json(
        StatusCode::OK,
        json!({
            "ok": true,
            "degraded": !reasons.is_empty(),
            "reasons": reasons,
            "service": "the-polls",
        }),
    )
}

pub async fn ready(State(state): State<WebState>) -> Response {
    match polls_store::ping(&state.app.db).await {
        Ok(()) => api_json(StatusCode::OK, json!({ "ready": true })),
        Err(_) => api_json(StatusCode::SERVICE_UNAVAILABLE, json!({ "ready": false })),
    }
}

pub async fn metrics(State(state): State<WebState>) -> Response {
    api_json(StatusCode::OK, state.app.metrics.snapshot())
}

pub async fn public_config(State(state): State<WebState>) -> Response {
    let effective = state.app.effective_config().await;
    api_json(
        StatusCode::OK,
        json!({
            "terms_version": DEFAULT_TERMS_VERSION,
            "base_amount_kobo": BASE_AMOUNT_KOBO,
            "base_amount_ngn": 100,
            "demo_mode": effective.demo_active(),
            "open_polls_now": effective.open_polls_now,
            "mode": effective.mode_label(),
            "payments_ready": effective.payments_ready(),
            "server_now": now_unix(),
        }),
    )
}

pub async fn terms_json() -> Response {
    api_json(
        StatusCode::OK,
        json!({
            "version": DEFAULT_TERMS_VERSION,
            "base_amount_kobo": BASE_AMOUNT_KOBO,
            "base_amount_ngn": 100,
            "fee_notice": "The ballot costs ₦100. Paystack adds its processing fee at checkout; the final amount is shown by Paystack before you pay.",
            "summary": "This is a paid mock poll, not an official election or scientific poll. No prizes or accuracy claims are made. A successful verified payment is required for one ballot. Card authorization signatures are checked for repeat cards where Paystack supplies one; other controls are soft abuse signals and cannot guarantee one person, one ballot. Late, duplicate, mismatched, or uncountable successful payments are submitted for a full refund. Paystack determines when a refund is processed.",
        }),
    )
}

pub async fn list_elections(State(state): State<WebState>) -> Response {
    let app = &state.app;
    let now = now_unix();
    let effective = app.effective_config().await;
    let rows = match elections::list_elections(&app.db).await {
        Ok(rows) => rows,
        Err(error) => return internal_error(&state, error),
    };
    let mut out = Vec::with_capacity(rows.len());
    for election in &rows {
        match election_value(app, election, &effective, now).await {
            Ok(value) => out.push(value),
            Err(error) => return internal_error(&state, error),
        }
    }
    api_json(StatusCode::OK, Value::Array(out))
}

pub async fn get_election(State(state): State<WebState>, Path(slug): Path<String>) -> Response {
    let app = &state.app;
    let effective = app.effective_config().await;
    let election = match elections::get_election_by_slug(&app.db, &slug).await {
        Ok(Some(election)) => election,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "not_found", "Poll not found"),
        Err(error) => return internal_error(&state, error),
    };
    match election_value(app, &election, &effective, now_unix()).await {
        Ok(value) => api_json(StatusCode::OK, value),
        Err(error) => internal_error(&state, error),
    }
}

pub async fn get_tally(State(state): State<WebState>, Path(slug): Path<String>) -> Response {
    let app = &state.app;
    let election = match elections::get_election_by_slug(&app.db, &slug).await {
        Ok(Some(election)) => election,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "not_found", "Poll not found"),
        Err(error) => return internal_error(&state, error),
    };
    match tallies::load_tally(&app.db, election.id, &election.title).await {
        Ok(tally) => api_json(
            StatusCode::OK,
            serde_json::to_value(tally).unwrap_or(Value::Null),
        ),
        Err(error) => internal_error(&state, error),
    }
}

pub async fn list_tallies(State(state): State<WebState>) -> Response {
    match tallies::list_tallies(&state.app.db).await {
        Ok(rows) => {
            let map: serde_json::Map<String, Value> = rows
                .into_iter()
                .filter_map(|(slug, tally)| {
                    serde_json::to_value(tally).ok().map(|value| (slug, value))
                })
                .collect();
            api_json(StatusCode::OK, json!({ "tallies": map }))
        }
        Err(error) => internal_error(&state, error),
    }
}

pub async fn get_receipt(
    State(state): State<WebState>,
    Path(receipt_id): Path<String>,
) -> Response {
    let Some(lookup) = polls_core::normalize_public_ref(&receipt_id) else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_receipt",
            "Receipt ID not recognised",
        );
    };
    match ballots::find_receipt(&state.app.db, &lookup).await {
        Ok(Some(receipt)) => {
            let public = polls_core::ReceiptPublic {
                receipt_id: receipt.receipt_id,
                ballot_code: receipt.vote_code,
                poll: receipt.poll,
                status: public_status(receipt.status),
                created_at: receipt.created_at,
                counted_at: receipt.counted_at,
            };
            api_json(
                StatusCode::OK,
                serde_json::to_value(public).unwrap_or(Value::Null),
            )
        }
        Ok(None) => api_error(StatusCode::NOT_FOUND, "not_found", "Receipt not found"),
        Err(error) => internal_error(&state, error),
    }
}

pub async fn vote_init_json(
    State(state): State<WebState>,
    headers: axum::http::HeaderMap,
    peer: crate::http::PeerAddr,
    axum::Json(request): axum::Json<polls_core::domain::VoteInitRequest>,
) -> Response {
    let ip = crate::http::client_key(&headers, peer.0, state.app.config.trusted_proxy_hops);
    if let Err(limited) = state
        .limits
        .check(polls_core::ratelimit::Namespace::VoteInit, &ip)
    {
        return crate::http::api_rate_limited(limited.retry_after);
    }
    let device = crate::http::header_str(&headers, "x-device-token");
    // Card/hosted checkout is retired; ignore any stale client channel and
    // settle on Pay with Transfer for every ballot.
    let mut request = request;
    request.channel = Channel::Transfer;
    match polls_service::vote::init_vote(&state.app, &request, device).await {
        Ok(outcome) => match outcome {
            polls_service::vote::VoteInitOutcome::CardRedirect { receipt_id, url } => api_json(
                StatusCode::OK,
                json!({
                    "receipt_id": receipt_id,
                    "channel": "card",
                    "base_amount_kobo": BASE_AMOUNT_KOBO,
                    "requested_amount_kobo": BASE_AMOUNT_KOBO,
                    "estimated_fee_kobo": 0,
                    "checkout_url": url,
                    "transfer": Value::Null,
                }),
            ),
            polls_service::vote::VoteInitOutcome::Transfer {
                receipt_id,
                instructions,
            } => {
                let requested = instructions.amount_kobo;
                api_json(
                    StatusCode::OK,
                    json!({
                        "receipt_id": receipt_id,
                        "channel": "transfer",
                        "base_amount_kobo": BASE_AMOUNT_KOBO,
                        "requested_amount_kobo": requested,
                        "estimated_fee_kobo": requested - BASE_AMOUNT_KOBO,
                        "checkout_url": Value::Null,
                        "transfer": instructions,
                    }),
                )
            }
        },
        Err(error) => api_service_error(error),
    }
}
