//! Background reconciliation and privacy retention loop.

use std::sync::Arc;
use std::time::Duration;

use polls_core::time::now_unix;
use polls_store::ballots;
use polls_store::refunds as store_refunds;
use polls_store::retention::run_retention;

use crate::error::ServiceError;
use crate::refunds::{RefundRefresh, refresh_refund, request_refund, sweep_unsent_refunds};
use crate::settlement::settle_reference;
use crate::state::App;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WorkerReport {
    pub expired: u64,
    pub checked: u64,
    pub refunds_reissued: u64,
    pub archived_elections: usize,
}

/// Spawn the five-minute reconciliation + retention worker.
pub fn spawn(app: Arc<App>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(300));
        loop {
            tick.tick().await;
            let now = now_unix();
            if let Err(error) = run_cycle(&app, now).await {
                tracing::error!(%error, "reconciliation cycle failed");
            }
        }
    });
}

pub async fn run_cycle(app: &App, now: i64) -> Result<WorkerReport, ServiceError> {
    let mut report = WorkerReport::default();

    report.expired += ballots::expire_stale_ballots(&app.db, now, 3_600).await?;

    let pending = ballots::pending_for_reconciliation(&app.db, now - 300).await?;
    for row in pending {
        report.checked += 1;
        if let Err(error) = settle_reference(app, &row.reference, None).await {
            tracing::warn!(%error, ballot_id = row.ballot_id, "reconciliation settlement failed");
        }
    }
    // Settling a pending payment can reveal an expired transfer; expire again.
    report.expired += ballots::expire_stale_ballots(&app.db, now, 3_600).await?;

    let polling = store_refunds::refunds_to_poll(&app.db, now - 600, 50).await?;
    for row in polling {
        match refresh_refund(app, row.ballot_id, &row.refund_reference, row.kind, now).await {
            Ok(RefundRefresh::NotFound) => {
                tracing::error!(
                    reference = %row.refund_reference,
                    "operations alert: provider has no record of refund; re-issuing"
                );
                if let Err(error) = request_refund(app, row.ballot_id, row.kind, now).await {
                    tracing::warn!(%error, "refund re-issue failed");
                }
            }
            Ok(RefundRefresh::Updated) => {}
            Err(error) => tracing::warn!(%error, "refund status refresh failed"),
        }
    }
    report.refunds_reissued += sweep_unsent_refunds(app, now).await?;

    let retention = run_retention(&app.db, now).await?;
    report.archived_elections = retention.archived_elections;

    let (stuck, attention) = ballots::health_counts(&app.db, now).await?;
    if stuck > 0 || attention > 0 {
        tracing::error!(
            "operations alert: {stuck} stuck payments, {attention} refunds need attention"
        );
    }
    Ok(report)
}
