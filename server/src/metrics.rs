//! In-process counters for the payment path.
//!
//! This is deliberately not a Prometheus client. The deployment is one process
//! with a SQLite file, and the numbers that actually page someone — did ballots
//! count, did refunds issue, is anything being throttled — fit in a handful of
//! atomics. Scrape `/api/metrics` and alert on deltas; `TraceLayer` carries the
//! per-request side (method, path, status, latency) into the log stream.
//!
//! Nothing here is per-user. No reference, receipt id, or address is recorded.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::prelude::*;
use crate::state::AppState;

#[derive(Default)]
pub(crate) struct Metrics {
    pub(crate) ballots_counted: AtomicU64,
    pub(crate) refunds_requested: AtomicU64,
    pub(crate) refunds_reissued: AtomicU64,
    pub(crate) duplicate_webhooks: AtomicU64,
    pub(crate) rate_limited: AtomicU64,
}

impl Metrics {
    pub(crate) fn inc(counter: &AtomicU64) {
        counter.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn add(counter: &AtomicU64, value: u64) {
        counter.fetch_add(value, Ordering::Relaxed);
    }

    pub(crate) fn snapshot(&self) -> Value {
        json!({
            "ballots_counted": self.ballots_counted.load(Ordering::Relaxed),
            "refunds_requested": self.refunds_requested.load(Ordering::Relaxed),
            "refunds_reissued": self.refunds_reissued.load(Ordering::Relaxed),
            "duplicate_webhooks": self.duplicate_webhooks.load(Ordering::Relaxed),
            "rate_limited": self.rate_limited.load(Ordering::Relaxed),
        })
    }
}

/// Span name and fields for one request.
///
/// Records the **path only**, never the query string. `/api/paystack/callback`
/// carries the private Paystack reference in `?reference=`, and the runbook
/// requires that it never reach a log. Building the span from `uri().path()`
/// enforces that at the source instead of relying on a per-route exclusion that
/// the next route addition would miss.
pub(crate) struct RequestSpan;

impl Clone for RequestSpan {
    fn clone(&self) -> Self {
        Self
    }
}

impl<B> tower_http::trace::MakeSpan<B> for RequestSpan {
    fn make_span(&mut self, request: &axum::http::Request<B>) -> tracing::Span {
        tracing::info_span!(
            "request",
            method = %request.method(),
            path = %request.uri().path(),
        )
    }
}

pub(crate) async fn metrics(State(state): State<AppState>) -> Response {
    let mut response = Json(state.metrics.snapshot()).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, max-age=0"),
    );
    response
}
