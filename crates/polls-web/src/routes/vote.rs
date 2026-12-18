use axum::extract::{Form, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use polls_core::domain::{Channel, VoteInitRequest};
use polls_core::ratelimit::Namespace;
use polls_service::metrics::Metrics;
use polls_service::vote::{VoteInitOutcome, init_vote};
use serde::Deserialize;

use crate::http::{
    client_key, device_cookie, device_token, html_error_with_link, html_rate_limited,
    internal_error, redirect,
};
use crate::routes::public::render_election_with_status;
use crate::state::WebState;

#[derive(Debug, Deserialize)]
pub struct VoteForm {
    pub election: String,
    pub candidate_party: String,
    #[serde(default)]
    pub country_code: Option<String>,
    #[serde(default)]
    pub state_code: Option<String>,
    #[serde(default)]
    pub accepted_terms: Option<String>,
    pub terms_version: String,
    pub channel: String,
}

pub async fn submit(
    State(state): State<WebState>,
    headers: HeaderMap,
    peer: crate::http::PeerAddr,
    Form(form): Form<VoteForm>,
) -> Response {
    let ip = client_key(&headers, peer.0, state.app.config.trusted_proxy_hops);
    if let Err(limited) = state.limits.check(Namespace::VoteInit, &ip) {
        Metrics::inc(&state.app.metrics.rate_limited);
        return html_rate_limited(&state, limited.retry_after);
    }
    let (token, new_token) = device_token(&headers);
    let channel: Channel = match form.channel.parse() {
        Ok(channel) => channel,
        Err(message) => {
            return match render_election_with_status(
                &state,
                &form.election,
                Some(message),
                StatusCode::BAD_REQUEST,
            )
            .await
            {
                Ok(response) => response,
                Err(error) => internal_error(&state, error),
            };
        }
    };
    let nonempty =
        |value: Option<String>| value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    let request = VoteInitRequest {
        election: form.election.clone(),
        candidate_party: form.candidate_party,
        country_code: nonempty(form.country_code),
        state_code: nonempty(form.state_code),
        accepted_terms: matches!(
            form.accepted_terms.as_deref(),
            Some("1" | "true" | "on" | "yes")
        ),
        terms_version: form.terms_version,
        channel,
    };
    let outcome = init_vote(&state.app, &request, Some(&token)).await;
    match outcome {
        Ok(VoteInitOutcome::CardRedirect { url, .. }) => with_device_cookie(
            redirect(&url),
            &token,
            new_token,
            state.app.config.cookie_secure,
        ),
        Ok(VoteInitOutcome::Transfer { receipt_id, .. }) => with_device_cookie(
            redirect(&format!("/receipt/{receipt_id}")),
            &token,
            new_token,
            state.app.config.cookie_secure,
        ),
        Err(error) => {
            use polls_service::ServiceError;
            let status =
                StatusCode::from_u16(error.http_status()).unwrap_or(StatusCode::BAD_REQUEST);
            match error {
                ServiceError::NotFound(message) => html_error_with_link(
                    &state,
                    StatusCode::NOT_FOUND,
                    "That poll is not here.",
                    &message,
                    "/",
                    "All polls",
                ),
                ServiceError::Store(_) | ServiceError::Internal(_) => internal_error(&state, error),
                other => {
                    let message = other.to_string();
                    match render_election_with_status(
                        &state,
                        &form.election,
                        Some(&message),
                        status,
                    )
                    .await
                    {
                        Ok(response) => response,
                        Err(error) => internal_error(&state, error),
                    }
                }
            }
        }
    }
}

fn with_device_cookie(
    mut response: Response,
    token: &str,
    new_token: bool,
    secure: bool,
) -> Response {
    if new_token && let Ok(value) = header::HeaderValue::from_str(&device_cookie(token, secure)) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}
