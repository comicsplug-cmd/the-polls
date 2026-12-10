use crate::error::ApiError;
use crate::metrics::Metrics;
use crate::models::{
    BASE_AMOUNT_KOBO, CallbackQuery, ElectionRow, InitData, PaystackEnvelope, ReceiptPublic,
    ReceiptRow, SettlementResult, TERMS_VERSION, TransferInstructions, VoteInitRequest,
    VoteInitResponse,
};
use crate::payments::{handle_refund_webhook, settle_reference};
use crate::prelude::*;
use crate::routes::public::public_election;
use crate::state::AppState;
use crate::util::{
    client_key, hmac256, normalize_public_ref, parse_date, public_status, rate_limited,
    transfer_gross_up, validate_location, verify_hmac512, webhook_event_key,
};

pub(crate) async fn init_vote(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(input): Json<VoteInitRequest>,
) -> Response {
    if !state.limits.allow(
        &format!(
            "vote-init:{}",
            client_key(&headers, Some(peer), state.config.trusted_proxy_hops)
        ),
        12,
        Duration::from_secs(300),
    ) {
        Metrics::inc(&state.metrics.rate_limited);
        return rate_limited("Too many checkout attempts. Wait a few minutes and try again.");
    }
    let effective = state.effective_config().await;
    if !effective.payments_ready() {
        return ApiError::response(
            StatusCode::SERVICE_UNAVAILABLE,
            if effective.demo_mode {
                "Test-mode checkout is not configured. Set a Paystack test secret, HMAC keys, and PAID_POLLING_ENABLED=1."
            } else {
                "Paid polling is not enabled. This poll is still in preview."
            },
        );
    }
    let secret = match state.config.paystack_secret.as_ref() {
        Some(s) => s,
        None => {
            return ApiError::response(
                StatusCode::SERVICE_UNAVAILABLE,
                "Checkout is not configured",
            );
        }
    };
    if !input.accepted_terms || input.terms_version != TERMS_VERSION {
        return ApiError::response(
            StatusCode::BAD_REQUEST,
            "Accept the current terms before continuing",
        );
    }
    if input.channel != "card" && input.channel != "transfer" {
        return ApiError::response(StatusCode::BAD_REQUEST, "Choose card or Pay with Transfer");
    }
    if let Err(msg) = validate_location(input.country_code.as_deref(), input.state_code.as_deref())
    {
        return ApiError::response(StatusCode::BAD_REQUEST, msg);
    }
    let election = match sqlx::query_as::<_, ElectionRow>("SELECT * FROM elections WHERE slug=?")
        .bind(&input.election)
        .fetch_optional(&state.db)
        .await
    {
        Ok(Some(e)) => e,
        Ok(None) => return ApiError::response(StatusCode::NOT_FOUND, "Poll not found"),
        Err(_) => {
            return ApiError::response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not validate poll",
            );
        }
    };
    if !public_election(&effective, election.clone(), vec![]).is_open {
        return ApiError::response(StatusCode::CONFLICT, "This poll is not accepting ballots");
    }
    let candidate: Option<i64> =
        match sqlx::query_scalar("SELECT id FROM candidates WHERE election_id=? AND party=?")
            .bind(election.id)
            .bind(input.candidate_party.trim().to_uppercase())
            .fetch_optional(&state.db)
            .await
        {
            Ok(candidate) => candidate,
            Err(_) => {
                return ApiError::response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Could not validate the candidate",
                );
            }
        };
    let candidate_id = match candidate {
        Some(id) => id,
        None => return ApiError::response(StatusCode::BAD_REQUEST, "Choose a listed candidate"),
    };

    let receipt_id = format!("pr_{}", hex::encode(random::<[u8; 16]>()));
    let reference = format!("poll_{}", hex::encode(random::<[u8; 16]>()));
    let now = Utc::now();
    let created_at = now.to_rfc3339();
    let expires_at = (now + ChronoDuration::hours(1)).to_rfc3339();
    let location = match (input.country_code.as_deref(), input.state_code.as_deref()) {
        (Some(country), Some(state)) => Some(format!("{}:{}", country, state)),
        (Some(country), None) => Some(country.to_owned()),
        _ => None,
    };
    let device_fingerprint = headers
        .get("x-device-token")
        .and_then(|v| v.to_str().ok())
        .filter(|v| v.len() >= 16 && v.len() <= 128)
        .and_then(|v| {
            state
                .config
                .device_hmac_key
                .as_ref()
                .map(|key| hmac256(key, &format!("election:{}:{}", election.id, v)))
        });
    let (requested, estimated_fee) = if input.channel == "transfer" {
        let gross = transfer_gross_up(BASE_AMOUNT_KOBO);
        (gross, gross - BASE_AMOUNT_KOBO)
    } else {
        (BASE_AMOUNT_KOBO, 0)
    };
    let transfer_expiry = if input.channel == "transfer" {
        Some(expires_at.clone())
    } else {
        None
    };

    let mut tx = match state.db.begin().await {
        Ok(tx) => tx,
        Err(_) => {
            return ApiError::response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not start checkout",
            );
        }
    };
    let insert_ballot = sqlx::query("INSERT INTO ballots(receipt_id,election_id,candidate_id,location,status,accepted_terms_version,accepted_terms_at,device_fingerprint,created_at) VALUES(?,?,?,?,'pending',?,?,?,?)")
        .bind(&receipt_id).bind(election.id).bind(candidate_id).bind(location).bind(TERMS_VERSION)
        .bind(&created_at).bind(device_fingerprint).bind(&created_at).execute(&mut *tx).await;
    if insert_ballot.is_err() {
        let _ = tx.rollback().await;
        return ApiError::response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not create receipt",
        );
    }
    let ballot_id = insert_ballot.unwrap().last_insert_rowid();
    let payinsert = sqlx::query("INSERT INTO payments(ballot_id,reference,base_amount_kobo,requested_amount_kobo,channel,transfer_expires_at,support_purge_at,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?)")
        .bind(ballot_id).bind(&reference).bind(BASE_AMOUNT_KOBO).bind(requested).bind(&input.channel)
        .bind(transfer_expiry).bind((now + ChronoDuration::days(365)).to_rfc3339()).bind(&created_at).bind(&created_at).execute(&mut *tx).await;
    if payinsert.is_err() || tx.commit().await.is_err() {
        return ApiError::response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not create checkout",
        );
    }

    let email = format!("{}@{}", reference, state.config.synthetic_domain);
    let api = if input.channel == "card" {
        let payload = json!({
            "email": email,
            "amount": BASE_AMOUNT_KOBO.to_string(),
            "reference": reference,
            "currency": "NGN",
            "channels": ["card"],
            "callback_url": format!("{}/api/paystack/callback", state.config.api_public_url.trim_end_matches('/'))
        });
        state
            .http
            .post(format!(
                "{}/transaction/initialize",
                state.config.paystack_api_base.trim_end_matches('/')
            ))
            .bearer_auth(secret)
            .json(&payload)
            .send()
            .await
    } else {
        let payload = json!({
            "email": email,
            "amount": requested.to_string(),
            "reference": reference,
            "currency": "NGN",
            "bank_transfer": { "account_expires_at": expires_at }
        });
        state
            .http
            .post(format!(
                "{}/charge",
                state.config.paystack_api_base.trim_end_matches('/')
            ))
            .bearer_auth(secret)
            .json(&payload)
            .send()
            .await
    };
    let envelope = match api {
        Ok(response) if response.status().is_success() => {
            match response.json::<PaystackEnvelope<InitData>>().await {
                Ok(e) if e.status => e,
                _ => {
                    mark_abandoned(&state.db, ballot_id).await;
                    return ApiError::response(
                        StatusCode::BAD_GATEWAY,
                        "Paystack could not start this payment. No ballot was counted.",
                    );
                }
            }
        }
        _ => {
            mark_abandoned(&state.db, ballot_id).await;
            return ApiError::response(
                StatusCode::BAD_GATEWAY,
                "Paystack could not start this payment. No ballot was counted.",
            );
        }
    };
    let data = match envelope.data {
        Some(data) if data.reference.as_deref() == Some(reference.as_str()) => data,
        _ => {
            mark_abandoned(&state.db, ballot_id).await;
            return ApiError::response(
                StatusCode::BAD_GATEWAY,
                "Payment provider returned an invalid checkout response",
            );
        }
    };
    let response = if input.channel == "card" {
        let url = data
            .authorization_url
            .filter(|url| url.starts_with("https://checkout.paystack.com/"));
        let url = match url {
            Some(url) => url,
            None => {
                mark_abandoned(&state.db, ballot_id).await;
                return ApiError::response(
                    StatusCode::BAD_GATEWAY,
                    "Payment provider returned an invalid checkout URL",
                );
            }
        };
        VoteInitResponse {
            receipt_id,
            channel: input.channel,
            base_amount_kobo: BASE_AMOUNT_KOBO,
            requested_amount_kobo: requested,
            estimated_fee_kobo: 0,
            checkout_url: Some(url),
            transfer: None,
        }
    } else {
        let bank = data
            .bank
            .as_ref()
            .and_then(|v| v.get("name").or_else(|| v.get("bank_name")))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let provider_expiry = data.expires_at.or(data.account_expires_at).or_else(|| {
            data.bank
                .as_ref()
                .and_then(|v| v.get("account_expires_at"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        });
        let requested_date = parse_date(&expires_at);
        let provider_date = provider_expiry.as_deref().and_then(parse_date);
        let effective_expiry = match (requested_date, provider_date) {
            (Some(requested), Some(provider)) => Some(requested.min(provider).to_rfc3339()),
            (Some(requested), None) => Some(requested.to_rfc3339()),
            (None, Some(provider)) => Some(provider.to_rfc3339()),
            _ => None,
        };
        if let Some(expiry) = &effective_expiry {
            let _ = sqlx::query("UPDATE payments SET transfer_expires_at=? WHERE reference=?")
                .bind(expiry)
                .bind(&reference)
                .execute(&state.db)
                .await;
        }
        VoteInitResponse {
            receipt_id,
            channel: input.channel,
            base_amount_kobo: BASE_AMOUNT_KOBO,
            requested_amount_kobo: requested,
            estimated_fee_kobo: estimated_fee,
            checkout_url: None,
            transfer: Some(TransferInstructions {
                bank,
                account_name: data.account_name,
                account_number: data.account_number,
                expires_at: effective_expiry,
                message: data.display_text.unwrap_or_else(|| {
                    "Transfer the exact amount to this temporary account before it expires.".into()
                }),
            }),
        }
    };
    Json(response).into_response()
}

pub(crate) async fn mark_abandoned(db: &SqlitePool, ballot_id: i64) {
    let _ = sqlx::query("UPDATE ballots SET status='abandoned' WHERE id=? AND status='pending'")
        .bind(ballot_id)
        .execute(db)
        .await;
}

pub(crate) async fn get_receipt(
    State(state): State<AppState>,
    Path(receipt_id): Path<String>,
) -> Response {
    let lookup = normalize_public_ref(&receipt_id);
    let Some(lookup) = lookup else {
        return ApiError::response(StatusCode::NOT_FOUND, "Receipt not found");
    };
    let result = sqlx::query_as::<_, ReceiptRow>("SELECT b.receipt_id,b.vote_code,e.title,b.status,b.created_at,b.counted_at FROM ballots b JOIN elections e ON e.id=b.election_id WHERE b.receipt_id=? OR b.vote_code=?")
        .bind(&lookup).bind(&lookup).fetch_optional(&state.db).await;
    match result {
        Ok(Some(r)) => {
            let mut response = Json(ReceiptPublic {
                receipt_id: r.receipt_id,
                ballot_code: r.vote_code,
                poll: r.title,
                status: public_status(&r.status).to_owned(),
                created_at: r.created_at,
                counted_at: r.counted_at,
            })
            .into_response();
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("no-store, max-age=0"),
            );
            response
        }
        Ok(None) => ApiError::response(StatusCode::NOT_FOUND, "Receipt not found"),
        Err(_) => ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Could not load receipt"),
    }
}

pub(crate) async fn paystack_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(key) = state.config.paystack_secret.as_ref() else {
        return ApiError::response(
            StatusCode::SERVICE_UNAVAILABLE,
            "Webhook verification is not configured",
        );
    };
    let Some(signature) = headers
        .get("x-paystack-signature")
        .and_then(|v| v.to_str().ok())
    else {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Invalid webhook signature");
    };
    if !verify_hmac512(key, &body, signature) {
        return ApiError::response(StatusCode::UNAUTHORIZED, "Invalid webhook signature");
    }
    let value: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => return ApiError::response(StatusCode::BAD_REQUEST, "Invalid webhook body"),
    };
    let event_type = value
        .get("event")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    if event_type.starts_with("refund.") {
        return handle_refund_webhook(&state, &value, event_type).await;
    }
    if event_type == "bank.transfer.rejected" {
        let reference = value
            .pointer("/data/reference")
            .and_then(Value::as_str)
            .unwrap_or("");
        let event_key = webhook_event_key(event_type, reference, &value);
        let mut tx = match state.db.begin().await {
            Ok(tx) => tx,
            Err(_) => {
                return ApiError::response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Payment event could not be processed",
                );
            }
        };
        let inserted = sqlx::query(
            "INSERT OR IGNORE INTO webhook_events(event_key,event_type,received_at) VALUES(?,?,?)",
        )
        .bind(event_key)
        .bind(event_type)
        .bind(Utc::now().to_rfc3339())
        .execute(&mut *tx)
        .await;
        match inserted {
            Ok(result) if result.rows_affected() == 0 => {
                let _ = tx.commit().await;
                return (StatusCode::OK, "ok").into_response();
            }
            Err(_) => {
                return ApiError::response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Payment event could not be processed",
                );
            }
            _ => {}
        }
        if sqlx::query("UPDATE ballots SET status='abandoned' WHERE id=(SELECT ballot_id FROM payments WHERE reference=?) AND status='pending'")
            .bind(reference).execute(&mut *tx).await.is_err() || tx.commit().await.is_err() {
            return ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, "Payment event could not be processed");
        }
        return (StatusCode::OK, "ok").into_response();
    }
    if event_type != "charge.success" {
        return (StatusCode::OK, "ignored").into_response();
    }
    let reference = value
        .pointer("/data/reference")
        .and_then(Value::as_str)
        .unwrap_or("");
    if reference.is_empty() {
        return ApiError::response(StatusCode::BAD_REQUEST, "Missing payment reference");
    }
    // Events can arrive for other transactions on the same Paystack account.
    // Acknowledge them so Paystack stops retrying; only known references settle.
    let known: Option<i64> = sqlx::query_scalar("SELECT 1 FROM payments WHERE reference=?")
        .bind(reference)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None);
    if known.is_none() {
        return (StatusCode::OK, "ignored").into_response();
    }
    let event_key = webhook_event_key(event_type, reference, &value);
    match settle_reference(&state, reference, Some((event_key, event_type))).await {
        // A delivery that changed nothing is a repeat: Paystack retries, or a
        // concurrent worker already settled it. Counting it here is the only
        // place it is observable — `settle_reference` short-circuits on a
        // terminal ballot before it ever reaches the event-insert branch.
        Ok(SettlementResult::NoChange | SettlementResult::DuplicateEvent) => {
            Metrics::inc(&state.metrics.duplicate_webhooks);
            (StatusCode::OK, "ok").into_response()
        }
        Ok(_) => (StatusCode::OK, "ok").into_response(),
        Err(_) => ApiError::response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Payment event could not be processed",
        ),
    }
}

pub(crate) async fn paystack_callback(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(query): Query<CallbackQuery>,
) -> Response {
    if !state.limits.allow(
        &format!(
            "callback:{}",
            client_key(&headers, Some(peer), state.config.trusted_proxy_hops)
        ),
        120,
        Duration::from_secs(60),
    ) {
        Metrics::inc(&state.metrics.rate_limited);
        return rate_limited("Too many receipt checks. Wait a moment and retry.");
    }
    let Some(reference) = query.reference else {
        return Redirect::to(&format!(
            "{}/",
            state.config.public_base_url.trim_end_matches('/')
        ))
        .into_response();
    };
    // This endpoint is unauthenticated and drives a provider Verify call, so the
    // reference itself needs a bucket: one payer's reference must not be usable
    // as a lever to hammer Paystack from a rotating set of source addresses.
    if !state.limits.allow(
        &format!("callback-ref:{}", reference),
        10,
        Duration::from_secs(60),
    ) {
        Metrics::inc(&state.metrics.rate_limited);
        return rate_limited("Too many receipt checks for this reference.");
    }
    let receipt = match sqlx::query_scalar::<_, String>("SELECT b.receipt_id FROM payments p JOIN ballots b ON b.id=p.ballot_id WHERE p.reference=?")
        .bind(&reference).fetch_optional(&state.db).await {
        Ok(Some(r)) => r,
        _ => return ApiError::response(StatusCode::NOT_FOUND, "Payment receipt not found"),
    };
    let _ = settle_reference(&state, &reference, None).await;
    Redirect::to(&format!(
        "{}/receipt/{}",
        state.config.public_base_url.trim_end_matches('/'),
        receipt
    ))
    .into_response()
}
