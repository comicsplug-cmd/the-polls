use crate::config::Config;
use crate::error::ApiError;
use crate::models::{
    BASE_AMOUNT_KOBO, CandidateRow, ElectionPublic, ElectionRow, TERMS_VERSION, TallyCandidate,
    TallyResponse,
};
use crate::prelude::*;
use crate::state::AppState;
use crate::util::parse_date;

pub(crate) async fn health(State(state): State<AppState>) -> Response {
    let database_ok = sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();
    if !database_ok {
        return ApiError::response(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    }
    let stuck_payments: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ballots WHERE status IN ('pending','verifying') AND datetime(created_at)<=datetime('now','-15 minutes')")
        .fetch_one(&state.db).await.unwrap_or(0);
    let attention_refunds: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ballots WHERE status='refund_failed'")
            .fetch_one(&state.db)
            .await
            .unwrap_or(0);
    // Operational warnings must not pull a healthy instance out of rotation.
    // `/api/health/ready` is the load-balancer probe; this endpoint is for
    // alerting.
    //
    // The payload is deliberately thin. This endpoint is unauthenticated, so it
    // reports *whether* something needs attention, never how much money is
    // affected or whether live payments are switched on. The counts stay in the
    // operator log line the reconciliation worker writes every five minutes.
    let mut reasons = Vec::new();
    if stuck_payments > 0 {
        reasons.push("stuck_payments");
    }
    if attention_refunds > 0 {
        reasons.push("refunds_needing_attention");
    }
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "degraded": !reasons.is_empty(),
            "reasons": reasons,
            "service": "the-polls-api",
        })),
    )
        .into_response()
}

pub(crate) async fn health_ready(State(state): State<AppState>) -> Response {
    match sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.db)
        .await
    {
        Ok(_) => (StatusCode::OK, Json(json!({"ready": true}))).into_response(),
        Err(_) => ApiError::response(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable"),
    }
}

pub(crate) async fn public_config(State(state): State<AppState>) -> Response {
    let effective = state.effective_config().await;
    let mut response = Json(json!({
        "terms_version": TERMS_VERSION,
        "base_amount_kobo": BASE_AMOUNT_KOBO,
        "base_amount_ngn": 100,
        "demo_mode": effective.demo_mode,
        "open_polls_now": effective.open_polls_now,
        "mode": effective.mode_label(),
        "payments_ready": effective.payments_ready(),
        "server_now": Utc::now().to_rfc3339()
    }))
    .into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, max-age=0"),
    );
    response
}

pub(crate) async fn terms() -> Json<Value> {
    Json(json!({
        "version": TERMS_VERSION,
        "base_amount_kobo": BASE_AMOUNT_KOBO,
        "base_amount_ngn": 100,
        "fee_notice": "The ballot costs ₦100. Paystack adds its processing fee at checkout; the final amount is shown by Paystack before you pay.",
        "summary": "This is a paid mock poll, not an official election or scientific poll. No prizes or accuracy claims are made. A successful verified payment is required for one ballot. Card authorization signatures are checked for repeat cards where Paystack supplies one; other controls are soft abuse signals and cannot guarantee one person, one ballot. Late, duplicate, mismatched, or uncountable successful payments are submitted for a full refund. Paystack determines when a refund is processed."
    }))
}

pub(crate) async fn list_elections(State(state): State<AppState>) -> Response {
    let elections = match sqlx::query_as::<_, ElectionRow>(
        "SELECT * FROM elections ORDER BY election_date, title",
    )
    .fetch_all(&state.db)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not load polls");
        }
    };
    let effective = state.effective_config().await;
    let mut out = Vec::new();
    for row in elections {
        let candidates = match load_candidates(&state.db, row.id).await {
            Ok(c) => c,
            Err(_) => {
                return ApiError::response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Could not load poll candidates",
                );
            }
        };
        out.push(public_election(&effective, row, candidates));
    }
    Json(out).into_response()
}

pub(crate) async fn get_election(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Response {
    let row = match sqlx::query_as::<_, ElectionRow>("SELECT * FROM elections WHERE slug=?")
        .bind(slug)
        .fetch_optional(&state.db)
        .await
    {
        Ok(Some(r)) => r,
        Ok(None) => return ApiError::response(StatusCode::NOT_FOUND, "Poll not found"),
        Err(_) => {
            return ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not load poll");
        }
    };
    let candidates = match load_candidates(&state.db, row.id).await {
        Ok(c) => c,
        Err(_) => {
            return ApiError::response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not load poll candidates",
            );
        }
    };
    let effective = state.effective_config().await;
    Json(public_election(&effective, row, candidates)).into_response()
}

pub(crate) async fn get_tally(State(state): State<AppState>, Path(slug): Path<String>) -> Response {
    let election = match sqlx::query_as::<_, ElectionRow>("SELECT * FROM elections WHERE slug=?")
        .bind(slug)
        .fetch_optional(&state.db)
        .await
    {
        Ok(Some(r)) => r,
        Ok(None) => return ApiError::response(StatusCode::NOT_FOUND, "Poll not found"),
        Err(_) => {
            return ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not load tally");
        }
    };
    match load_tally(&state, &election).await {
        Ok(tally) => Json(tally).into_response(),
        Err(_) => ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not load tally"),
    }
}

/// Every poll's tally keyed by slug, in one response.
///
/// The home page previously issued one request per poll — 29 renders of the
/// same three queries — and then started 29 independent client timers. One
/// endpoint and one timer keeps a single home page from being the busiest
/// client of the API.
pub(crate) async fn list_tallies(State(state): State<AppState>) -> Response {
    let elections = match sqlx::query_as::<_, ElectionRow>(
        "SELECT * FROM elections ORDER BY election_date, title",
    )
    .fetch_all(&state.db)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not load tallies");
        }
    };
    let mut tallies = serde_json::Map::with_capacity(elections.len());
    for election in &elections {
        match load_tally(&state, election).await {
            Ok(tally) => {
                if let Ok(value) = serde_json::to_value(&tally) {
                    tallies.insert(election.slug.clone(), value);
                }
            }
            Err(_) => {
                return ApiError::response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Could not load tallies",
                );
            }
        }
    }
    let mut response = Json(json!({"tallies": tallies})).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, max-age=0"),
    );
    response
}

pub(crate) async fn load_tally(
    state: &AppState,
    election: &ElectionRow,
) -> Result<TallyResponse, sqlx::Error> {
    let mut results = sqlx::query_as::<_, (String, String, Option<String>, i64)>(
        "SELECT c.party,c.name,c.running_mate,COUNT(b.id) FROM candidates c LEFT JOIN ballots b ON b.candidate_id=c.id AND b.status='counted' WHERE c.election_id=? GROUP BY c.id ORDER BY COUNT(b.id) DESC,c.party")
        .bind(election.id).fetch_all(&state.db).await?
        .into_iter().map(|(party,name,running_mate,total)| TallyCandidate {party,name,running_mate,total}).collect::<Vec<_>>();
    // A frozen archive wins over live ballots. Archives are written for polls
    // that closed more than 60 days ago, so a settlement that lands after
    // archival will never appear here. That is a deliberate non-guarantee: past
    // the retention window the public record is closed, not merely old.
    let archive = sqlx::query_as::<_, (String, String, i64)>(
            "SELECT party,candidate_label,total FROM tally_archives WHERE election_id=? ORDER BY total DESC,party")
            .bind(election.id).fetch_all(&state.db).await?;
    let archived = !archive.is_empty();
    if archived {
        results = archive
            .into_iter()
            .map(|(party, name, total)| TallyCandidate {
                party,
                name,
                running_mate: None,
                total,
            })
            .collect();
    }
    // Report when the data changed, not when the request was served. Returning
    // `Utc::now()` here made a cached or stale read indistinguishable from a
    // fresh one. Both sources are already timestamped, so ask them.
    let updated_at = if archived {
        sqlx::query_scalar::<_, Option<String>>(
            "SELECT MAX(archived_at) FROM tally_archives WHERE election_id=?",
        )
        .bind(election.id)
        .fetch_one(&state.db)
        .await
    } else {
        sqlx::query_scalar::<_, Option<String>>(
            "SELECT MAX(counted_at) FROM ballots WHERE election_id=? AND status='counted'",
        )
        .bind(election.id)
        .fetch_one(&state.db)
        .await
    }
    .ok()
    .flatten();
    let total_counted = results.iter().map(|r| r.total).sum();
    Ok(TallyResponse {
        election: election.title.clone(),
        total_counted,
        updated_at,
        results,
    })
}

pub(crate) async fn load_candidates(
    db: &SqlitePool,
    id: i64,
) -> Result<Vec<CandidateRow>, sqlx::Error> {
    sqlx::query_as::<_, CandidateRow>(
        "SELECT id,party,name,running_mate FROM candidates WHERE election_id=? ORDER BY party",
    )
    .bind(id)
    .fetch_all(db)
    .await
}

pub(crate) fn public_election(
    config: &Config,
    row: ElectionRow,
    candidates: Vec<CandidateRow>,
) -> ElectionPublic {
    let now = Utc::now();
    let demo = config.demo_mode;
    // `OPEN_POLLS_NOW` is an explicit early-launch switch: it ignores the
    // scheduled opening time but never bypasses the closing deadline or an
    // operator force-close.
    let open = demo
        || config.open_polls_now
        || parse_date(&row.open_at).map(|d| now >= d).unwrap_or(false);
    let not_closed = demo
        || (parse_date(&row.close_at).map(|d| now <= d).unwrap_or(false)
            && row.force_closed_at.is_none());
    // Demo mode (test keys only) deliberately ignores roster and schedule so the
    // full payment loop can be rehearsed before launch. Live mode does not.
    let roster_ready = demo || row.roster_status == "ready";
    ElectionPublic {
        slug: row.slug,
        title: row.title,
        region: row.region,
        election_date: row.election_date,
        open_at: row.open_at,
        close_at: row.close_at,
        server_now: now.to_rfc3339(),
        included: row.included != 0,
        roster_status: row.roster_status,
        source_url: row.source_url,
        source_label: row.source_label,
        is_open: config.payments_ready()
            && row.included != 0
            && roster_ready
            && open
            && not_closed,
        demo_mode: demo,
        candidates,
    }
}
