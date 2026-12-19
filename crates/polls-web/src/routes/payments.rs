use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use polls_core::crypto::verify_hmac512;
use polls_core::ratelimit::Namespace;
use polls_core::time::now_unix;
use polls_service::metrics::Metrics;
use polls_service::webhook;
use serde::Deserialize;
use serde_json::json;

use crate::http::{
    api_error, api_json, client_key, header_str, html_rate_limited, internal_error, redirect,
};
use crate::state::WebState;

#[derive(Debug, Deserialize)]
pub struct CallbackQuery {
    pub reference: Option<String>,
}

pub async fn webhook(State(state): State<WebState>, headers: HeaderMap, body: Bytes) -> Response {
    let app = &state.app;
    let effective = app.effective_config().await;
    let Some(secret) = effective.paystack_secret.as_deref() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "not_configured",
            "Webhook verification is not configured",
        );
    };
    let Some(signature) = header_str(&headers, "x-paystack-signature") else {
        return api_error(
            StatusCode::UNAUTHORIZED,
            "invalid_signature",
            "Invalid webhook signature",
        );
    };
    if !verify_hmac512(secret, &body, signature) {
        return api_error(
            StatusCode::UNAUTHORIZED,
            "invalid_signature",
            "Invalid webhook signature",
        );
    }
    let value: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "invalid_json",
                "Invalid webhook body",
            );
        }
    };
    match webhook::handle_event(app, &value, now_unix()).await {
        Ok(()) => api_json(StatusCode::OK, json!({ "ok": true })),
        Err(error) => {
            tracing::error!(%error, "webhook processing failed");
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "webhook_failed",
                "Payment event could not be processed",
            )
        }
    }
}

pub async fn callback(
    State(state): State<WebState>,
    headers: HeaderMap,
    peer: crate::http::PeerAddr,
    Query(query): Query<CallbackQuery>,
) -> Response {
    let app = &state.app;
    let ip = client_key(&headers, peer.0, app.config.trusted_proxy_hops);
    if let Err(limited) = state.limits.check(Namespace::CallbackIp, &ip) {
        Metrics::inc(&app.metrics.rate_limited);
        return html_rate_limited(&state, limited.retry_after);
    }
    let Some(reference) = query.reference.filter(|r| !r.trim().is_empty()) else {
        return redirect("/");
    };
    if let Err(limited) = state.limits.check(Namespace::CallbackReference, &reference) {
        Metrics::inc(&app.metrics.rate_limited);
        return html_rate_limited(&state, limited.retry_after);
    }
    let receipt_id = match polls_store::ballots::receipt_id_for_reference(&app.db, &reference).await
    {
        Ok(Some(receipt_id)) => receipt_id,
        Ok(None) => return redirect("/find"),
        Err(error) => return internal_error(&state, error),
    };
    if let Err(error) = polls_service::settlement::settle_reference(app, &reference, None).await {
        tracing::warn!(%error, "callback settlement failed; reconciliation will retry");
    }
    redirect(&format!("/receipt/{receipt_id}"))
}
