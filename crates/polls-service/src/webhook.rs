//! Paystack webhook event dispatch. The web layer verifies the HMAC signature
//! over the raw body before calling this module.

use polls_core::crypto::sha256_hex;
use polls_store::ballots;
use serde_json::Value;

use crate::error::ServiceError;
use crate::metrics::Metrics;
use crate::refunds;
use crate::settlement::{SettlementResult, settle_reference};
use crate::state::App;

pub fn event_key(event_type: &str, reference: &str, value: &Value) -> String {
    let event_id = value
        .pointer("/data/id")
        .map(Value::to_string)
        .unwrap_or_default();
    sha256_hex(&format!("{event_type}:{reference}:{event_id}"))
}

pub async fn handle_event(app: &App, value: &Value, now: i64) -> Result<(), ServiceError> {
    let event_type = value
        .get("event")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    if event_type.starts_with("refund.") {
        return refunds::handle_refund_webhook(app, value, event_type, now).await;
    }
    if event_type == "bank.transfer.rejected" {
        let reference = value
            .pointer("/data/reference")
            .and_then(Value::as_str)
            .unwrap_or("");
        let key = event_key(event_type, reference, value);
        ballots::handle_transfer_rejected(&app.db, &key, event_type, reference, now).await?;
        return Ok(());
    }
    if event_type != "charge.success" {
        return Ok(());
    }
    let reference = value
        .pointer("/data/reference")
        .and_then(Value::as_str)
        .unwrap_or("");
    if reference.is_empty() {
        return Err(ServiceError::Validation("Missing payment reference".into()));
    }
    // Events for other transactions on the same Paystack account are acknowledged
    // so Paystack stops retrying; only known references settle.
    if ballots::receipt_id_for_reference(&app.db, reference)
        .await?
        .is_none()
    {
        return Ok(());
    }
    let key = event_key(event_type, reference, value);
    match settle_reference(app, reference, Some((key, event_type.to_owned()))).await? {
        SettlementResult::NoChange | SettlementResult::DuplicateEvent => {
            Metrics::inc(&app.metrics.duplicate_webhooks);
        }
        SettlementResult::Counted | SettlementResult::RefundRequired => {}
    }
    Ok(())
}
