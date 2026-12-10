use crate::db::audit;
use crate::error::ApiError;
use crate::metrics::Metrics;
use crate::config::TOGGLE_KEYS;
use crate::models::{
    AdminAccountRow, AdminElectionRow, CloseRequest, CreateAdminRequest, LoginRequest,
    LookupRequest, RefundQueueRow, RefundRequest, SetAdminActiveRequest, SettingRequest,
    TERMS_VERSION,
};
use crate::payments::request_refund;
use crate::prelude::*;
use crate::state::AppState;
use crate::util::{client_key, ct_eq, hash_password, hmac256, rate_limited};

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
    // Accounts created in the console verify against their own database hash.
    // The environment hash remains only as the bootstrap credential: it is
    // seeded into the same table at startup, so after that the row and the
    // environment agree, and the row path below is the one that runs.
    let username = req.username.trim();
    let account = sqlx::query_as::<_, (i64, String)>(
        "SELECT id,password_hash FROM admins WHERE username=? AND active=1",
    )
    .bind(username)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();
    let (candidate_admin_id, configured_hash) = match &account {
        Some((id, hash)) => (Some(*id), Some(hash.clone())),
        None => {
            let env_admin_id = if username == state.config.admin_username {
                sqlx::query_scalar::<_, i64>(
                    "SELECT id FROM admins WHERE username=? AND active=1",
                )
                .bind(username)
                .fetch_optional(&state.db)
                .await
                .ok()
                .flatten()
            } else {
                None
            };
            (env_admin_id, state.config.admin_password_hash.clone())
        }
    };
    let Some(configured) = configured_hash else {
        return ApiError::response(
            StatusCode::SERVICE_UNAVAILABLE,
            "Admin authentication is not configured",
        );
    };
    let Ok(parsed_hash) = argon2::PasswordHash::new(&configured) else {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Invalid credentials");
    };
    // Verify the password even when the username is wrong. Returning early on a
    // bad username made that branch measurably faster and skipped the hash
    // entirely, which is a free oracle for guessing the operator's username.
    let password_ok = argon2::Argon2::default()
        .verify_password(req.password.as_bytes(), &parsed_hash)
        .is_ok();
    if !password_ok || candidate_admin_id.is_none() {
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
    let admin_id = candidate_admin_id.expect("checked above");
    let _ = sqlx::query("UPDATE admins SET last_login_at=? WHERE id=?")
        .bind(Utc::now().to_rfc3339())
        .bind(admin_id)
        .execute(&state.db)
        .await;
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

/// Every toggleable switch with its effective value and where it came from:
/// a console row wins over the environment default, and the console says so.
async fn settings_snapshot(state: &AppState, effective: &crate::config::Config) -> Result<Vec<Value>, sqlx::Error> {
    let overridden: Vec<String> = sqlx::query_scalar("SELECT key FROM admin_settings")
        .fetch_all(&state.db)
        .await?;
    Ok(TOGGLE_KEYS
        .iter()
        .map(|key| {
            json!({
                "key": key,
                "enabled": effective.toggle_value(key).unwrap_or(false),
                "source": if overridden.iter().any(|k| k == key) { "console" } else { "environment" },
            })
        })
        .collect())
}

pub(crate) async fn admin_overview(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(session) = admin_session(&state, &headers, false).await else {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Admin session required");
    };
    let effective = state.effective_config().await;
    // Rotate the CSRF token on this authenticated read so a page reload can
    // recover write access without signing in again. The previous token stops
    // working, which also bounds a token copied out of browser state.
    let csrf = hex::encode(random::<[u8; 32]>());
    let csrf_token = match state.config.admin_session_hmac_key.as_ref() {
        Some(key) => {
            let csrf_hash = hmac256(key, &csrf);
            match sqlx::query("UPDATE admin_sessions SET csrf_hash=? WHERE token_hash=?")
                .bind(&csrf_hash)
                .bind(&session.0)
                .execute(&state.db)
                .await
            {
                Ok(_) => csrf,
                Err(_) => String::new(),
            }
        }
        None => String::new(),
    };
    let settings = settings_snapshot(&state, &effective).await.unwrap_or_default();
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
    let paystack_key_mode = match effective.paystack_secret.as_deref() {
        Some(key) if key.starts_with("sk_live_") => "live",
        Some(key) if key.starts_with("sk_test_") => "test",
        Some(_) => "unknown",
        None => "missing",
    };
    Json(json!({
        "mode": effective.mode_label(),
        "demo_mode": effective.demo_mode,
        "open_polls_now": effective.open_polls_now,
        "paystack_key_mode": paystack_key_mode,
        "payments_ready": effective.payments_ready(),
        "launch_gates_complete": effective.launch_gates_complete(),
        "terms_version": TERMS_VERSION,
        "csrf_token": csrf_token,
        "settings": settings,
        "current_admin_id": session.1,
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

pub(crate) async fn admin_settings_list(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if admin_session(&state, &headers, false).await.is_none() {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Admin session required");
    }
    let effective = state.effective_config().await;
    match settings_snapshot(&state, &effective).await {
        Ok(settings) => Json(json!({"settings": settings})).into_response(),
        Err(_) => ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not read console settings"),
    }
}

pub(crate) async fn admin_setting_set(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SettingRequest>,
) -> Response {
    let Some(session) = admin_session(&state, &headers, true).await else {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Admin session required");
    };
    if !TOGGLE_KEYS.contains(&req.key.as_str()) {
        return ApiError::response(StatusCode::BAD_REQUEST, "Unknown setting");
    }
    let now = Utc::now().to_rfc3339();
    if sqlx::query(
        "INSERT INTO admin_settings(key,value,updated_by,updated_at) VALUES(?,?,?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_by=excluded.updated_by,updated_at=excluded.updated_at",
    )
    .bind(&req.key)
    .bind(req.enabled.to_string())
    .bind(session.1)
    .bind(&now)
    .execute(&state.db)
    .await
    .is_err()
    {
        return ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not save the setting");
    }
    audit(
        &state.db,
        session.1,
        "setting_changed",
        &req.key,
        json!({"enabled": req.enabled}),
    )
    .await;
    let effective = state.effective_config().await;
    match settings_snapshot(&state, &effective).await {
        Ok(settings) => Json(json!({"ok": true, "settings": settings})).into_response(),
        Err(_) => ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not read console settings"),
    }
}

pub(crate) async fn admin_accounts_list(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let Some(session) = admin_session(&state, &headers, false).await else {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Admin session required");
    };
    match sqlx::query_as::<_, AdminAccountRow>(
        "SELECT id,username,active,created_at,last_login_at FROM admins ORDER BY username",
    )
    .fetch_all(&state.db)
    .await
    {
        Ok(rows) => Json(json!({"accounts": rows, "current_admin_id": session.1})).into_response(),
        Err(_) => ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not read admin accounts"),
    }
}

pub(crate) async fn admin_create_account(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateAdminRequest>,
) -> Response {
    let Some(session) = admin_session(&state, &headers, true).await else {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Admin session required");
    };
    let username = req.username.trim();
    let valid_username = (3..=64).contains(&username.chars().count())
        && username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !valid_username {
        return ApiError::response(
            StatusCode::BAD_REQUEST,
            "Username must be 3-64 characters using letters, numbers, dots, underscores or hyphens",
        );
    }
    let password_chars = req.password.chars().count();
    if password_chars < 16 {
        return ApiError::response(StatusCode::BAD_REQUEST, "Password must be at least 16 characters");
    }
    if password_chars > 256 {
        return ApiError::response(StatusCode::BAD_REQUEST, "Password is too long");
    }
    let password_hash = match hash_password(&req.password) {
        Ok(hash) => hash,
        Err(_) => {
            return ApiError::response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not create the admin account",
            )
        }
    };
    let created = sqlx::query_scalar::<_, i64>(
        "INSERT INTO admins(username,password_hash,created_at) VALUES(?,?,?) RETURNING id",
    )
    .bind(username)
    .bind(&password_hash)
    .bind(Utc::now().to_rfc3339())
    .fetch_one(&state.db)
    .await;
    let id = match created {
        Ok(id) => id,
        Err(error) if error.to_string().contains("UNIQUE") => {
            return ApiError::response(StatusCode::CONFLICT, "That username is already taken");
        }
        Err(_) => {
            return ApiError::response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not create the admin account",
            )
        }
    };
    audit(&state.db, session.1, "admin_created", username, json!({})).await;
    let mut response = Json(json!({"ok": true, "id": id, "username": username})).into_response();
    *response.status_mut() = StatusCode::CREATED;
    response
}

pub(crate) async fn admin_set_account_active(
    State(state): State<AppState>,
    Path(target_id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<SetAdminActiveRequest>,
) -> Response {
    let Some(session) = admin_session(&state, &headers, true).await else {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Admin session required");
    };
    let target = sqlx::query_as::<_, (String, i64)>(
        "SELECT username,active FROM admins WHERE id=?",
    )
    .bind(target_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();
    let Some((target_username, _)) = target else {
        return ApiError::response(StatusCode::NOT_FOUND, "Admin account not found");
    };
    if !req.active && target_id == session.1 {
        return ApiError::response(
            StatusCode::CONFLICT,
            "You cannot disable your own account while signed in. Another admin must do it.",
        );
    }
    if !req.active {
        let active_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM admins WHERE active=1",
        )
        .fetch_one(&state.db)
        .await
        .unwrap_or(0);
        if active_count <= 1 {
            return ApiError::response(
                StatusCode::CONFLICT,
                "The last active admin cannot be disabled",
            );
        }
    }
    if sqlx::query("UPDATE admins SET active=? WHERE id=?")
        .bind(req.active as i64)
        .bind(target_id)
        .execute(&state.db)
        .await
        .is_err()
    {
        return ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not update the admin account");
    }
    audit(
        &state.db,
        session.1,
        if req.active { "admin_activated" } else { "admin_deactivated" },
        &target_username,
        json!({}),
    )
    .await;
    Json(json!({"ok": true, "id": target_id, "active": req.active})).into_response()
}

pub(crate) async fn admin_reopen_election(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CloseRequest>,
) -> Response {
    let Some(session) = admin_session(&state, &headers, true).await else {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Admin session required");
    };
    let result = sqlx::query(
        "UPDATE elections SET force_closed_at=NULL WHERE slug=? AND force_closed_at IS NOT NULL",
    )
    .bind(&req.election)
    .execute(&state.db)
    .await;
    match result {
        Ok(r) if r.rows_affected() > 0 => {
            audit(
                &state.db,
                session.1,
                "reopen_election",
                &req.election,
                json!({}),
            )
            .await;
            Json(json!({"ok": true, "status": "reopened"})).into_response()
        }
        Ok(_) => ApiError::response(StatusCode::NOT_FOUND, "Poll not found or not force-closed"),
        Err(_) => ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not reopen poll"),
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
    // Joining admins means disabling an account kills its live sessions at
    // once instead of leaving an 8-hour window behind.
    let row = sqlx::query_as::<_, (String,i64,String)>("SELECT s.token_hash,s.admin_id,s.csrf_hash FROM admin_sessions s JOIN admins a ON a.id=s.admin_id WHERE s.token_hash=? AND s.expires_at>? AND a.active=1")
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
