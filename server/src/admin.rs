use crate::db::audit;
use crate::error::ApiError;
use crate::metrics::Metrics;
use crate::models::{
    AdminElectionRow, CloseRequest, LoginRequest, LookupRequest, RefundQueueRow, RefundRequest,
    TERMS_VERSION,
};
use crate::payments::request_refund;
use crate::prelude::*;
use crate::state::AppState;
use crate::util::{client_key, ct_eq, hmac256, rate_limited};

pub(crate) async fn admin_login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> Response {
    if !state.limits.allow(
        &format!(
            "admin-login:{}",
            client_key(&headers, Some(peer), state.config.trusted_proxy_hops)
        ),
        5,
        Duration::from_secs(600),
    ) {
        Metrics::inc(&state.metrics.rate_limited);
        return rate_limited("Too many sign-in attempts. Try again in ten minutes.");
    }
    let Some(configured) = state.config.admin_password_hash.as_ref() else {
        return ApiError::response(
            StatusCode::SERVICE_UNAVAILABLE,
            "Admin authentication is not configured",
        );
    };
    let parsed_hash = match argon2::PasswordHash::new(configured) {
        Ok(p) => p,
        Err(_) => {
            return ApiError::response(
                StatusCode::SERVICE_UNAVAILABLE,
                "Admin authentication is not configured",
            );
        }
    };
    // Verify the password even when the username is wrong. Returning early on a
    // bad username made that branch measurably faster and skipped the hash
    // entirely, which is a free oracle for guessing the operator's username.
    let username_ok = req.username == state.config.admin_username;
    let password_ok = argon2::Argon2::default()
        .verify_password(req.password.as_bytes(), &parsed_hash)
        .is_ok();
    if !(username_ok && password_ok) {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Invalid credentials");
    }
    let Some(key) = state.config.admin_session_hmac_key.as_ref() else {
        return ApiError::response(
            StatusCode::SERVICE_UNAVAILABLE,
            "Admin sessions are not configured",
        );
    };
    let token = hex::encode(random::<[u8; 32]>());
    let csrf = hex::encode(random::<[u8; 32]>());
    let expires_at = (Utc::now() + ChronoDuration::hours(8)).to_rfc3339();
    let token_hash = hmac256(key, &token);
    let csrf_hash = hmac256(key, &csrf);
    let admin_id =
        sqlx::query_scalar::<_, i64>("SELECT id FROM admins WHERE username=? AND active=1")
            .bind(&req.username)
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);
    let Some(admin_id) = admin_id else {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Invalid credentials");
    };
    if sqlx::query("INSERT INTO admin_sessions(token_hash,admin_id,csrf_hash,expires_at,created_at) VALUES(?,?,?,?,?)")
        .bind(token_hash).bind(admin_id).bind(csrf_hash).bind(expires_at).bind(Utc::now().to_rfc3339()).execute(&state.db).await.is_err() {
        return ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not create admin session");
    }
    let secure = if state.config.cookie_secure {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "polls_admin={}; Path=/api/admin; HttpOnly; SameSite=Strict; Max-Age=28800{}",
        token, secure
    );
    let mut response = Json(json!({"ok":true,"csrf_token":csrf})).into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, HeaderValue::from_str(&cookie).unwrap());
    response
}

pub(crate) async fn admin_logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(session) = admin_session(&state, &headers, true).await else {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Admin session required");
    };
    let _ = sqlx::query("DELETE FROM admin_sessions WHERE token_hash=?")
        .bind(session.0)
        .execute(&state.db)
        .await;
    let mut response = Json(json!({"ok":true})).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static(
            "polls_admin=; Path=/api/admin; HttpOnly; SameSite=Strict; Max-Age=0",
        ),
    );
    response
}

pub(crate) async fn admin_refunds(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if admin_session(&state, &headers, false).await.is_none() {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Admin session required");
    }
    // Never default a store failure to an empty queue. The console is the only
    // human path to a stuck refund, and it is most likely to be opened during
    // an incident — i.e. exactly when the database is unhealthy. An empty list
    // here would read as "nothing to do".
    let rows = match sqlx::query_as::<_, RefundQueueRow>("SELECT b.receipt_id,e.title AS election,b.status,p.actual_amount_kobo,p.refund_status,p.refund_reference FROM ballots b JOIN elections e ON e.id=b.election_id LEFT JOIN payments p ON p.ballot_id=b.id WHERE b.status IN ('refund_pending','refunding','refund_failed') OR p.refund_status IN ('pending','needs_attention','failed') ORDER BY b.created_at")
        .fetch_all(&state.db).await {
        Ok(rows) => rows,
        Err(_) => return ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the refund queue. This is a store fault, not an empty queue."),
    };
    Json(json!({"refunds":rows})).into_response()
}

pub(crate) async fn admin_overview(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if admin_session(&state, &headers, false).await.is_none() {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Admin session required");
    }
    let rows = match sqlx::query_as::<_, AdminElectionRow>(
        "SELECT e.slug,e.title,e.open_at,e.close_at,e.included,e.roster_status,e.force_closed_at,
            (SELECT COUNT(*) FROM ballots b WHERE b.election_id=e.id AND b.status='counted') AS counted,
            (SELECT COUNT(*) FROM ballots b WHERE b.election_id=e.id AND b.status IN ('pending','verifying')) AS awaiting_payment,
            (SELECT COUNT(*) FROM ballots b WHERE b.election_id=e.id AND b.status IN ('refund_pending','refunding','refund_failed')) AS refunds
         FROM elections e ORDER BY e.election_date,e.title",
    )
    .fetch_all(&state.db)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return ApiError::response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not read poll state. This is a store fault, not a missing roster.",
            );
        }
    };
    // The secret itself never leaves the deployment environment. The console
    // only needs to know which mode is configured so an operator can tell a
    // test-key preview from a live deployment.
    let paystack_key_mode = match state.config.paystack_secret.as_deref() {
        Some(key) if key.starts_with("sk_live_") => "live",
        Some(key) if key.starts_with("sk_test_") => "test",
        Some(_) => "unknown",
        None => "missing",
    };
    Json(json!({
        "mode": state.config.mode_label(),
        "demo_mode": state.config.demo_mode,
        "open_polls_now": state.config.open_polls_now,
        "paystack_key_mode": paystack_key_mode,
        "payments_ready": state.config.payments_ready(),
        "launch_gates_complete": state.config.launch_gates_complete(),
        "terms_version": TERMS_VERSION,
        "elections": rows
    }))
    .into_response()
}

pub(crate) async fn admin_risk_signals(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if admin_session(&state, &headers, false).await.is_none() {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Admin session required");
    }
    let rows = match sqlx::query_as::<_, (String, i64, i64)>(
        "SELECT e.title,COUNT(DISTINCT b.device_fingerprint),COUNT(b.id) FROM ballots b JOIN elections e ON e.id=b.election_id WHERE b.device_fingerprint IS NOT NULL AND EXISTS (SELECT 1 FROM ballots other WHERE other.election_id=b.election_id AND other.device_fingerprint=b.device_fingerprint AND other.id<>b.id) GROUP BY e.id ORDER BY e.title"
    ).fetch_all(&state.db).await {
        Ok(rows) => rows,
        Err(_) => return ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not read abuse signals. This is a store fault, not an empty result."),
    };
    let signals: Vec<Value> = rows.into_iter().map(|(poll,repeated_groups,ballots)| json!({"poll":poll,"repeated_device_groups":repeated_groups,"ballots_with_repeats":ballots})).collect();
    Json(json!({"signals":signals,"notice":"These election-scoped HMAC device-token repeats are soft abuse signals only. They do not identify a person and never block a ballot."})).into_response()
}

pub(crate) async fn admin_lookup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<LookupRequest>,
) -> Response {
    let Some(session) = admin_session(&state, &headers, true).await else {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Admin session required");
    };
    let row = match sqlx::query_as::<_, (String,String,String,Option<i64>,Option<i64>,Option<i64>,Option<String>)>(
        "SELECT b.receipt_id,e.title,b.status,p.base_amount_kobo,p.requested_amount_kobo,p.actual_amount_kobo,p.refund_status FROM payments p JOIN ballots b ON b.id=p.ballot_id JOIN elections e ON e.id=b.election_id WHERE p.reference=?")
        .bind(req.reference.trim()).fetch_optional(&state.db).await {
        Ok(row) => row,
        Err(_) => return ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the payment reference"),
    };
    if let Some(row) = row {
        // Anything paid above the required total is retained, not refunded
        // automatically. Surface it so support can act on a receipt instead of
        // discovering the surplus from a Paystack statement.
        let surplus = match (row.5, row.4) {
            (Some(actual), Some(requested)) if actual > requested => Some(actual - requested),
            _ => None,
        };
        audit(&state.db, session.1, "payment_lookup", &row.0, json!({})).await;
        Json(json!({"receipt_id":row.0,"poll":row.1,"status":row.2,"base_amount_kobo":row.3,"requested_amount_kobo":row.4,"actual_amount_kobo":row.5,"surplus_kobo":surplus,"refund_status":row.6})).into_response()
    } else {
        ApiError::response(StatusCode::NOT_FOUND, "Payment reference not found")
    }
}

pub(crate) async fn admin_refund(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RefundRequest>,
) -> Response {
    let Some(session) = admin_session(&state, &headers, true).await else {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Admin session required");
    };
    let row = match sqlx::query_as::<_, (i64,Option<i64>,String,Option<String>)>("SELECT b.id,p.actual_amount_kobo,b.status,p.refund_status FROM ballots b JOIN payments p ON p.ballot_id=b.id WHERE b.receipt_id=?")
        .bind(&req.receipt_id).fetch_optional(&state.db).await {
        Ok(row) => row,
        // A database failure is not "this receipt does not exist"; reporting it
        // as 404 would tell an operator to stop looking when the real fault is
        // the store.
        Err(_) => return ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the receipt"),
    };
    let Some((id, amount, status, refund_status)) = row else {
        return ApiError::response(StatusCode::NOT_FOUND, "Receipt not found");
    };
    // A refund with no provider status has never been sent — that is exactly the
    // stranded case a crash between settlement and the Paystack call produces,
    // and the operator must be able to clear it by hand. `needs_attention` is
    // deliberately excluded: the runbook resolves those in Paystack.
    let retryable = matches!(status.as_str(), "refund_pending" | "refund_failed")
        && matches!(refund_status.as_deref(), None | Some("failed" | "rejected"));
    if amount.unwrap_or(0) <= 0 || !retryable {
        return ApiError::response(StatusCode::CONFLICT, "This receipt has no retryable refund");
    }
    audit(
        &state.db,
        session.1,
        "refund_retry",
        &req.receipt_id,
        json!({}),
    )
    .await;
    match request_refund(&state, id, amount.unwrap()).await {
        Ok(()) => Json(json!({"ok":true,"message":"Refund request sent to Paystack; check again for its processed status."})).into_response(),
        Err(_) => ApiError::response(StatusCode::BAD_GATEWAY, "Paystack could not confirm the refund request. It needs attention."),
    }
}

pub(crate) async fn admin_refund_check(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RefundRequest>,
) -> Response {
    let Some(session) = admin_session(&state, &headers, true).await else {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Admin session required");
    };
    let Some(secret) = state.config.paystack_secret.as_ref() else {
        return ApiError::response(
            StatusCode::SERVICE_UNAVAILABLE,
            "Payment provider is not configured",
        );
    };
    let row = match sqlx::query_as::<_, (i64,Option<String>,String)>("SELECT b.id,p.refund_reference,b.status FROM ballots b JOIN payments p ON p.ballot_id=b.id WHERE b.receipt_id=?")
        .bind(&req.receipt_id).fetch_optional(&state.db).await {
        Ok(row) => row,
        Err(_) => return ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the refund record"),
    };
    let Some((ballot_id, Some(refund_reference), _)) = row else {
        return ApiError::response(StatusCode::NOT_FOUND, "Refund reference not found");
    };
    let url = format!(
        "{}/refund?reference={}",
        state.config.paystack_api_base.trim_end_matches('/'),
        refund_reference
    );
    let response = match state.http.get(url).bearer_auth(secret).send().await {
        Ok(r) => r,
        Err(_) => {
            return ApiError::response(
                StatusCode::BAD_GATEWAY,
                "Could not check refund status with Paystack",
            );
        }
    };
    let body: Value = match response.json().await {
        Ok(v) => v,
        Err(_) => {
            return ApiError::response(
                StatusCode::BAD_GATEWAY,
                "Could not read refund status from Paystack",
            );
        }
    };
    let data = body
        .get("data")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .cloned()
        .or_else(|| body.get("data").filter(|v| v.is_object()).cloned());
    let Some(data) = data else {
        return ApiError::response(
            StatusCode::NOT_FOUND,
            "Paystack has no refund record for this reference yet",
        );
    };
    let provider_status = data
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("pending");
    let normalized = match provider_status.to_lowercase().as_str() {
        "processed" | "success" => "processed",
        "failed" | "rejected" => "failed",
        "needs-attention" | "needs_attention" => "needs_attention",
        "processing" => "processing",
        _ => "pending",
    };
    let now = Utc::now().to_rfc3339();
    let _ = sqlx::query("UPDATE payments SET refund_status=?,refund_last_checked_at=?,updated_at=? WHERE ballot_id=?")
        .bind(normalized).bind(&now).bind(&now).bind(ballot_id).execute(&state.db).await;
    let ballot_status = if normalized == "processed" {
        "refunded"
    } else if normalized == "failed" || normalized == "needs_attention" {
        "refund_failed"
    } else {
        "refunding"
    };
    let _ = sqlx::query("UPDATE ballots SET status=? WHERE id=? AND status IN ('refund_pending','refunding','refund_failed')")
        .bind(ballot_status).bind(ballot_id).execute(&state.db).await;
    audit(
        &state.db,
        session.1,
        "refund_status_check",
        &req.receipt_id,
        json!({"status":normalized}),
    )
    .await;
    Json(json!({"receipt_id":req.receipt_id,"refund_status":normalized,"message":if normalized == "needs_attention" {"Paystack requires manual follow-up. No payer bank details are stored here."} else {"Status refreshed from Paystack."}})).into_response()
}

pub(crate) async fn admin_force_close(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CloseRequest>,
) -> Response {
    let Some(session) = admin_session(&state, &headers, true).await else {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Admin session required");
    };
    let result = sqlx::query(
        "UPDATE elections SET force_closed_at=? WHERE slug=? AND force_closed_at IS NULL",
    )
    .bind(Utc::now().to_rfc3339())
    .bind(&req.election)
    .execute(&state.db)
    .await;
    match result {
        Ok(r) if r.rows_affected() > 0 => {
            audit(
                &state.db,
                session.1,
                "force_close",
                &req.election,
                json!({}),
            )
            .await;
            Json(json!({"ok":true,"status":"closed"})).into_response()
        }
        Ok(_) => ApiError::response(StatusCode::NOT_FOUND, "Poll not found or already closed"),
        Err(_) => ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not close poll"),
    }
}

pub(crate) async fn admin_session(
    state: &AppState,
    headers: &HeaderMap,
    require_csrf: bool,
) -> Option<(String, i64)> {
    let key = state.config.admin_session_hmac_key.as_ref()?;
    let cookie = headers.get(header::COOKIE)?.to_str().ok()?;
    let token = cookie
        .split(';')
        .find_map(|piece| piece.trim().strip_prefix("polls_admin="))?;
    let token_hash = hmac256(key, token);
    let row = sqlx::query_as::<_, (String,i64,String)>("SELECT token_hash,admin_id,csrf_hash FROM admin_sessions WHERE token_hash=? AND expires_at>? ")
        .bind(&token_hash).bind(Utc::now().to_rfc3339()).fetch_optional(&state.db).await.ok()??;
    if require_csrf {
        let csrf = headers.get("x-csrf-token")?.to_str().ok()?;
        let csrf_hash = hmac256(key, csrf);
        if !ct_eq(row.2.as_bytes(), csrf_hash.as_bytes()) {
            return None;
        }
    }
    Some((row.0, row.1))
}
