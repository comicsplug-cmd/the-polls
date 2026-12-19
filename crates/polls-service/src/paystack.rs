//! Paystack HTTP client: initialize card checkout, charge transfer, verify a
//! transaction, request a refund and poll a refund status.
//!
//! The browser callback and webhook body are never trusted as payment proof;
//! only `verify_transaction` is authoritative.

use std::fmt;

use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub enum PaystackError {
    /// Network/timeout/5xx: outcome unknown, safe to retry under the same reference.
    Transport(String),
    /// Provider explicitly rejected the request.
    Rejected(String),
}

impl fmt::Display for PaystackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(message) | Self::Rejected(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for PaystackError {}

#[derive(Debug, Deserialize)]
struct Envelope<T> {
    status: bool,
    #[serde(default)]
    message: Option<String>,
    data: Option<T>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InitData {
    pub authorization_url: Option<String>,
    pub reference: Option<String>,
    pub display_text: Option<String>,
    #[serde(default)]
    pub bank: Option<Value>,
    #[serde(default)]
    pub account_number: Option<String>,
    #[serde(default)]
    pub account_name: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub account_expires_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VerifiedTransaction {
    pub id: i64,
    pub reference: String,
    pub status: String,
    pub amount: i64,
    pub currency: Option<String>,
    pub paid_at: Option<String>,
    pub channel: Option<String>,
    pub fees: Option<i64>,
    pub authorization: Option<AuthData>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuthData {
    pub signature: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ProviderRefund {
    pub status: String,
}

fn message_from_body(body: &Value, fallback: &str) -> String {
    body.get("message")
        .and_then(Value::as_str)
        .filter(|m| !m.trim().is_empty())
        .unwrap_or(fallback)
        .to_owned()
}

async fn read_json(response: reqwest::Response) -> Result<(bool, Value), PaystackError> {
    let success = response.status().is_success();
    let status_code = response.status();
    let body: Value = response.json().await.map_err(|e| {
        PaystackError::Transport(format!("provider returned unreadable response: {e}"))
    })?;
    if !success {
        return Err(PaystackError::Rejected(message_from_body(
            &body,
            &format!("provider returned HTTP {status_code}"),
        )));
    }
    Ok((success, body))
}

/// Check that a secret key is accepted by Paystack without moving money.
/// Uses the read-only balance endpoint.
pub async fn verify_key(
    http: &reqwest::Client,
    base: &str,
    secret: &str,
) -> Result<(), PaystackError> {
    let response = http
        .get(format!("{}/balance", base.trim_end_matches('/')))
        .bearer_auth(secret)
        .send()
        .await
        .map_err(|e| PaystackError::Transport(format!("could not reach payment provider: {e}")))?;
    let (_, body) = read_json(response).await?;
    if body.get("status").and_then(Value::as_bool) == Some(true) {
        Ok(())
    } else {
        Err(PaystackError::Rejected(message_from_body(
            &body,
            "provider rejected the key",
        )))
    }
}

async fn initialize_transaction(
    http: &reqwest::Client,
    base: &str,
    secret: &str,
    payload: &Value,
) -> Result<InitData, PaystackError> {
    let response = http
        .post(format!(
            "{}/transaction/initialize",
            base.trim_end_matches('/')
        ))
        .bearer_auth(secret)
        .json(payload)
        .send()
        .await
        .map_err(|e| PaystackError::Transport(format!("could not reach payment provider: {e}")))?;
    let (_, body) = read_json(response).await?;
    let envelope: Envelope<InitData> = serde_json::from_value(body)
        .map_err(|e| PaystackError::Transport(format!("invalid provider response: {e}")))?;
    if !envelope.status {
        return Err(PaystackError::Rejected(
            envelope
                .message
                .unwrap_or_else(|| "provider rejected checkout".into()),
        ));
    }
    envelope
        .data
        .ok_or_else(|| PaystackError::Transport("provider response had no data".into()))
}

/// Hosted checkout restricted to the card channel (the default when the
/// merchant account has card payments active).
pub async fn initialize_card(
    http: &reqwest::Client,
    base: &str,
    secret: &str,
    email: &str,
    reference: &str,
    amount_kobo: i64,
    callback_url: &str,
) -> Result<InitData, PaystackError> {
    let payload = json!({
        "email": email,
        "amount": amount_kobo.to_string(),
        "reference": reference,
        "currency": "NGN",
        "channels": ["card"],
        "callback_url": callback_url,
    });
    initialize_transaction(http, base, secret, &payload).await
}

/// Hosted checkout with no channel restriction: Paystack offers whichever
/// payment channels are active on the merchant account. Used when the card
/// channel is not active, so checkout can still complete through another
/// channel instead of failing outright.
pub async fn initialize_hosted(
    http: &reqwest::Client,
    base: &str,
    secret: &str,
    email: &str,
    reference: &str,
    amount_kobo: i64,
    callback_url: &str,
) -> Result<InitData, PaystackError> {
    let payload = json!({
        "email": email,
        "amount": amount_kobo.to_string(),
        "reference": reference,
        "currency": "NGN",
        "callback_url": callback_url,
    });
    initialize_transaction(http, base, secret, &payload).await
}

pub async fn charge_transfer(
    http: &reqwest::Client,
    base: &str,
    secret: &str,
    email: &str,
    reference: &str,
    amount_kobo: i64,
    expires_at_rfc3339: &str,
) -> Result<InitData, PaystackError> {
    let payload = json!({
        "email": email,
        "amount": amount_kobo.to_string(),
        "reference": reference,
        "currency": "NGN",
        "bank_transfer": { "account_expires_at": expires_at_rfc3339 },
    });
    let response = http
        .post(format!("{}/charge", base.trim_end_matches('/')))
        .bearer_auth(secret)
        .json(&payload)
        .send()
        .await
        .map_err(|e| PaystackError::Transport(format!("could not reach payment provider: {e}")))?;
    let (_, body) = read_json(response).await?;
    let envelope: Envelope<InitData> = serde_json::from_value(body)
        .map_err(|e| PaystackError::Transport(format!("invalid provider response: {e}")))?;
    if !envelope.status {
        return Err(PaystackError::Rejected(
            envelope
                .message
                .unwrap_or_else(|| "provider rejected transfer".into()),
        ));
    }
    envelope
        .data
        .ok_or_else(|| PaystackError::Transport("provider response had no data".into()))
}

pub async fn verify_transaction(
    http: &reqwest::Client,
    base: &str,
    secret: &str,
    reference: &str,
) -> Result<VerifiedTransaction, PaystackError> {
    let response = http
        .get(format!(
            "{}/transaction/verify/{}",
            base.trim_end_matches('/'),
            reference
        ))
        .bearer_auth(secret)
        .send()
        .await
        .map_err(|e| PaystackError::Transport(format!("could not reach payment provider: {e}")))?;
    let (_, body) = read_json(response).await?;
    let envelope: Envelope<VerifiedTransaction> = serde_json::from_value(body)
        .map_err(|e| PaystackError::Transport(format!("invalid provider response: {e}")))?;
    if !envelope.status {
        return Err(PaystackError::Rejected(
            envelope
                .message
                .unwrap_or_else(|| "verification failed".into()),
        ));
    }
    envelope
        .data
        .ok_or_else(|| PaystackError::Transport("provider response had no data".into()))
}

pub async fn request_refund(
    http: &reqwest::Client,
    base: &str,
    secret: &str,
    transaction_identifier: &str,
    refund_reference: &str,
    amount_kobo: Option<i64>,
) -> Result<ProviderRefund, PaystackError> {
    let mut payload = json!({
        "transaction": transaction_identifier,
        "currency": "NGN",
        "reference": refund_reference,
    });
    if let Some(amount) = amount_kobo {
        payload["amount"] = json!(amount);
    }
    let response = http
        .post(format!("{}/refund", base.trim_end_matches('/')))
        .bearer_auth(secret)
        .json(&payload)
        .send()
        .await
        .map_err(|e| PaystackError::Transport(format!("could not reach payment provider: {e}")))?;
    let (_, body) = read_json(response).await?;
    let envelope: Envelope<Value> = serde_json::from_value(body)
        .map_err(|e| PaystackError::Transport(format!("invalid provider response: {e}")))?;
    if !envelope.status {
        return Err(PaystackError::Rejected(
            envelope.message.unwrap_or_else(|| "refund rejected".into()),
        ));
    }
    let status = envelope
        .data
        .as_ref()
        .and_then(|data| data.get("status"))
        .and_then(Value::as_str)
        .unwrap_or("pending")
        .to_owned();
    Ok(ProviderRefund { status })
}

/// Fetch the provider status of a refund by our idempotency reference.
/// `Ok(None)` means the provider has no record of that reference.
pub async fn fetch_refund(
    http: &reqwest::Client,
    base: &str,
    secret: &str,
    refund_reference: &str,
) -> Result<Option<String>, PaystackError> {
    let response = http
        .get(format!(
            "{}/refund?reference={}",
            base.trim_end_matches('/'),
            refund_reference
        ))
        .bearer_auth(secret)
        .send()
        .await
        .map_err(|e| PaystackError::Transport(format!("could not reach payment provider: {e}")))?;
    let (_, body) = read_json(response).await?;
    if body.get("status").and_then(Value::as_bool) == Some(false) {
        return Err(PaystackError::Rejected(message_from_body(
            &body,
            "refund lookup failed",
        )));
    }
    let data = body.get("data").and_then(|data| {
        data.as_array()
            .and_then(|items| items.first())
            .cloned()
            .or_else(|| data.is_object().then(|| data.clone()))
    });
    Ok(data.and_then(|d| d.get("status").and_then(Value::as_str).map(str::to_owned)))
}

/// Normalize provider refund statuses to our six stored values.
pub fn normalize_refund_status(status: &str) -> &'static str {
    match status.to_ascii_lowercase().as_str() {
        "processed" | "success" => "processed",
        "failed" | "rejected" => "failed",
        "needs-attention" | "needs_attention" => "needs_attention",
        "processing" => "processing",
        _ => "pending",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_provider_statuses() {
        assert_eq!(normalize_refund_status("processed"), "processed");
        assert_eq!(normalize_refund_status("SUCCESS"), "processed");
        assert_eq!(
            normalize_refund_status("needs-attention"),
            "needs_attention"
        );
        assert_eq!(normalize_refund_status("rejected"), "failed");
        assert_eq!(normalize_refund_status("processing"), "processing");
        assert_eq!(normalize_refund_status("queued"), "pending");
    }
}
