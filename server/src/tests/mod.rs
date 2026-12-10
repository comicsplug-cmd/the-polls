//! Integration suite.
//!
//! Kept out of the crate root so `main.rs` stays wiring only. These tests build
//! the real handlers against an in-memory SQLite database and a mock Paystack, so
//! they exercise the settlement path end to end rather than mocking it away.

use crate::admin::*;
use crate::config::Config;
use crate::db::*;
use crate::metrics::Metrics;
use crate::models::*;
use crate::payments::*;
use crate::prelude::*;
use crate::routes::public::*;
use crate::routes::vote::*;
use crate::state::*;
use crate::util::*;
use crate::workers::*;

use axum::{extract::Query, routing::get};
use sqlx::sqlite::SqlitePoolOptions;
use std::sync::Arc;
use tokio::{sync::Mutex, task::JoinHandle};

#[derive(Clone, Default)]
struct MockPaystack {
    transactions: Arc<Mutex<HashMap<String, Value>>>,
    refund_requests: Arc<Mutex<Vec<Value>>>,
    provider_requests: Arc<Mutex<Vec<Value>>>,
}

async fn mock_verify(
    State(mock): State<MockPaystack>,
    Path(reference): Path<String>,
) -> Json<Value> {
    let tx = mock.transactions.lock().await.get(&reference).cloned();
    match tx {
        Some(data) => Json(json!({"status":true,"message":"ok","data":data})),
        None => Json(json!({"status":false,"message":"not found"})),
    }
}

async fn mock_initialize(
    State(mock): State<MockPaystack>,
    Json(value): Json<Value>,
) -> Json<Value> {
    mock.provider_requests.lock().await.push(value.clone());
    Json(
        json!({"status":true,"data":{"reference":value["reference"],"authorization_url":"https://checkout.paystack.com/mock-session"}}),
    )
}

async fn mock_charge(State(mock): State<MockPaystack>, Json(value): Json<Value>) -> Json<Value> {
    mock.provider_requests.lock().await.push(value.clone());
    let expiry = value
        .pointer("/bank_transfer/account_expires_at")
        .cloned()
        .unwrap_or(Value::Null);
    Json(
        json!({"status":true,"data":{"reference":value["reference"],"display_text":"Transfer exact amount","bank":{"name":"Test Bank","account_expires_at":expiry},"account_number":"0123456789","account_name":"Paystack temporary account"}}),
    )
}

async fn mock_refund(State(mock): State<MockPaystack>, Json(value): Json<Value>) -> Json<Value> {
    mock.refund_requests.lock().await.push(value.clone());
    Json(json!({"status":true,"data":{"status":"pending","reference":value["reference"]}}))
}

async fn mock_refund_list(
    State(_mock): State<MockPaystack>,
    Query(_query): Query<HashMap<String, String>>,
) -> Json<Value> {
    Json(json!({"status":true,"data":[]}))
}

async fn mock_server() -> (String, MockPaystack, JoinHandle<()>) {
    let mock = MockPaystack::default();
    let app = Router::new()
        .route("/transaction/verify/{reference}", get(mock_verify))
        .route("/transaction/initialize", post(mock_initialize))
        .route("/charge", post(mock_charge))
        .route("/refund", post(mock_refund).get(mock_refund_list))
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{}", address), mock, server)
}

/// The socket peer the rate limiter falls back to when no proxy header is
/// trustworthy. Tests call handlers directly, so it is supplied by hand.
fn test_peer() -> ConnectInfo<SocketAddr> {
    ConnectInfo("203.0.113.9:41234".parse().unwrap())
}

fn test_config(api_base: String) -> Config {
    Config {
        bind: "127.0.0.1:0".into(),
        database_url: "sqlite::memory:".into(),
        public_base_url: "https://polls.example.test".into(),
        api_public_url: "https://api.polls.example.test".into(),
        paystack_api_base: api_base,
        paystack_secret: Some("sk_live_test_fixture".into()),
        synthetic_domain: "receipts.invalid".into(),
        device_hmac_key: Some("device-test-key".into()),
        card_fingerprint_hmac_key: Some("card-test-key".into()),
        vote_code_hmac_key: Some("card-test-key".into()),
        admin_password_hash: Some("test-hash".into()),
        admin_session_hmac_key: Some("admin-session-test-key".into()),
        admin_username: "admin".into(),
        trusted_proxy_hops: 1,
        cookie_secure: true,
        paid_polling_enabled: true,
        demo_mode: false,
        open_polls_now: false,
        terms_approved: true,
        fee_pass_through_confirmed: true,
        legal_review_approved: true,
        paystack_live_approved: true,
        roster_verification_approved: true,
        payment_refund_rehearsals_complete: true,
        production_domain_configured: true,
        backups_and_restore_verified: true,
        refund_reserve_ready: true,
        admin_controls_verified: true,
    }
}

async fn test_state(api_base: String) -> AppState {
    let db = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&db).await.unwrap();
    seed_elections(&db).await.unwrap();
    let now = Utc::now();
    sqlx::query("UPDATE elections SET included=1,roster_status='ready',open_at=?,close_at=? WHERE slug='president-2027'")
        .bind((now - ChronoDuration::minutes(5)).to_rfc3339())
        .bind((now + ChronoDuration::hours(1)).to_rfc3339())
        .execute(&db).await.unwrap();
    AppState {
        db,
        http: Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap(),
        limits: RateLimits::default(),
        config: test_config(api_base),
        metrics: Arc::new(Metrics::default()),
    }
}

async fn insert_payment(
    state: &AppState,
    reference: &str,
    channel: &str,
    requested: i64,
    paid_at: &str,
    expiry: Option<String>,
) -> i64 {
    let election_id: i64 =
        sqlx::query_scalar("SELECT id FROM elections WHERE slug='president-2027'")
            .fetch_one(&state.db)
            .await
            .unwrap();
    let candidate_id: i64 =
        sqlx::query_scalar("SELECT id FROM candidates WHERE election_id=? ORDER BY party LIMIT 1")
            .bind(election_id)
            .fetch_one(&state.db)
            .await
            .unwrap();
    let receipt = format!("pr_{}", hex::encode(random::<[u8; 16]>()));
    let now = Utc::now().to_rfc3339();
    let b = sqlx::query("INSERT INTO ballots(receipt_id,election_id,candidate_id,location,status,accepted_terms_version,accepted_terms_at,device_fingerprint,created_at) VALUES(?,?,?,'NG:LA','pending',?,?,?,?)")
        .bind(receipt).bind(election_id).bind(candidate_id).bind(TERMS_VERSION).bind(&now).bind(hmac256("device-test-key","device"))
        .bind(&now).execute(&state.db).await.unwrap().last_insert_rowid();
    let transfer_expiry = if channel == "transfer" {
        expiry.or(Some(
            (Utc::now() + ChronoDuration::minutes(30)).to_rfc3339(),
        ))
    } else {
        None
    };
    sqlx::query("INSERT INTO payments(ballot_id,reference,base_amount_kobo,requested_amount_kobo,channel,transfer_expires_at,support_purge_at,created_at,updated_at,paid_at) VALUES(?,?,?,?,?,?,?,?,?,?)")
        .bind(b).bind(reference).bind(BASE_AMOUNT_KOBO).bind(requested).bind(channel).bind(transfer_expiry)
        .bind((Utc::now()+ChronoDuration::days(365)).to_rfc3339()).bind(&now).bind(&now).bind(paid_at)
        .execute(&state.db).await.unwrap();
    b
}

#[allow(clippy::too_many_arguments)]
async fn put_verified(
    mock: &MockPaystack,
    reference: &str,
    id: i64,
    channel: &str,
    amount: i64,
    requested: i64,
    paid_at: &str,
    signature: Option<&str>,
    currency: &str,
) {
    let authorization = signature
        .map(|s| json!({"signature":s}))
        .unwrap_or(Value::Null);
    mock.transactions.lock().await.insert(
        reference.to_owned(),
        json!({
            "id":id,"reference":reference,"status":"success","amount":amount,
            "requested_amount":requested,"currency":currency,"paid_at":paid_at,
            "channel":channel,"fees":0,"authorization":authorization
        }),
    );
}

async fn response_json(response: Response) -> Value {
    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&body).unwrap()
}

#[tokio::test]
async fn launch_gates_require_live_mode_security_and_each_signoff() {
    let mut state = test_state("http://127.0.0.1:1".into()).await;
    assert!(state.config.launch_gates_complete());

    state.config.paystack_secret = Some("sk_test_fixture".into());
    assert!(!state.config.launch_gates_complete());
    state.config.paystack_secret = Some("sk_live_test_fixture".into());

    state.config.cookie_secure = false;
    assert!(!state.config.launch_gates_complete());
    state.config.cookie_secure = true;

    state.config.legal_review_approved = false;
    assert!(!state.config.launch_gates_complete());
    state.config.legal_review_approved = true;

    // Terms sign-off is its own gate, not a substring of the version label.
    state.config.terms_approved = false;
    assert!(!state.config.launch_gates_complete());
    state.config.terms_approved = true;
    assert!(state.config.launch_gates_complete());
}

#[test]
fn public_receipts_accept_random_id_and_paystack_derived_ballot_code() {
    let id = format!("pr_{}", hex::encode(random::<[u8; 16]>()));
    assert_eq!(normalize_public_ref(&id), Some(id.clone()));
    assert_eq!(normalize_public_ref("pr_short"), None);
    assert_eq!(
        normalize_public_ref(&format!("pr_{}x", "0".repeat(32))),
        None
    );

    let code = vote_code_for("card-test-key", 1, "2026-12-31T23:59:59Z", "123456789");
    assert!(code.starts_with("TP26-"));
    assert!(normalize_public_ref(&code).is_some());
    assert!(normalize_public_ref(&code.to_lowercase()).is_some());
    assert_eq!(normalize_public_ref("TP26-1234567-12345678"), None);
    // A non-numeric year prefix is malformed; a different two-digit year is not.
    assert_eq!(normalize_public_ref("TPXX-12345678-12345678"), None);
    assert_ne!(
        vote_code_for("card-test-key", 2, "2026-12-31T23:59:59Z", "123456789"),
        code
    );

    // A poll closing in the next cycle mints the next prefix, and that code is
    // still recognised. Hardcoding TP26 would have made every 2027 ballot code
    // unlookupable.
    let next_cycle = vote_code_for("card-test-key", 1, "2027-01-04T23:59:59Z", "123456789");
    assert!(next_cycle.starts_with("TP27-"));
    assert_eq!(normalize_public_ref(&next_cycle), Some(next_cycle.clone()));
}

#[test]
fn client_key_ignores_client_supplied_forwarded_for_entries() {
    // One trusted proxy appended the real peer after the client's own header.
    let mut spoofed = HeaderMap::new();
    spoofed.insert(
        "x-forwarded-for",
        HeaderValue::from_static("1.2.3.4, 203.0.113.9"),
    );
    assert_eq!(client_key(&spoofed, None, 1), "203.0.113.9");

    let mut clean = HeaderMap::new();
    clean.insert("x-forwarded-for", HeaderValue::from_static("203.0.113.9"));
    assert_eq!(client_key(&clean, None, 1), "203.0.113.9");

    // Two proxies: the client address is the second entry from the right, not
    // the edge proxy's address.
    let mut two_hops = HeaderMap::new();
    two_hops.insert(
        "x-forwarded-for",
        HeaderValue::from_static("203.0.113.9, 198.51.100.7"),
    );
    assert_eq!(client_key(&two_hops, None, 2), "203.0.113.9");

    // Fewer entries than expected hops: do not trust the list at all.
    let mut short = HeaderMap::new();
    short.insert("x-forwarded-for", HeaderValue::from_static("1.2.3.4"));
    assert_eq!(
        client_key(&short, Some("198.51.100.7:1234".parse().unwrap()), 2),
        "198.51.100.7"
    );

    // No header: fall back to the socket peer rather than a shared bucket.
    assert_eq!(
        client_key(
            &HeaderMap::new(),
            Some("198.51.100.7:1234".parse().unwrap()),
            1
        ),
        "198.51.100.7"
    );
}

#[test]
fn transfer_fee_gross_up_rounds_up_with_one_kobo_buffer() {
    assert_eq!(transfer_gross_up(10_000), 10_154);
    assert!(transfer_gross_up(10_000) > 10_000);
}

#[test]
fn webhook_signature_uses_raw_body_hmac_sha512() {
    let body = br#"{"event":"charge.success"}"#;
    let mut mac = HmacSha512::new_from_slice(b"secret").unwrap();
    mac.update(body);
    let signature = hex::encode(mac.finalize().into_bytes());
    assert!(verify_hmac512("secret", body, &signature));
    assert!(!verify_hmac512("wrong", body, &signature));
    assert!(!verify_hmac512(
        "secret",
        br#"{"event":"charge.failed"}"#,
        &signature
    ));
}

#[test]
fn consent_location_validation_accepts_optional_ng_state_and_rejects_invalid() {
    assert!(validate_location(None, None).is_ok());
    assert!(validate_location(Some("NG"), Some("LA")).is_ok());
    assert!(validate_location(Some("NG"), Some("XX")).is_err());
    assert!(validate_location(Some("US"), Some("LA")).is_err());
}

#[tokio::test]
async fn concurrent_callback_settlement_counts_one_ballot_once() {
    let (base, mock, server) = mock_server().await;
    let state = test_state(base).await;
    let reference = "poll_concurrent_1";
    let paid_at = Utc::now().to_rfc3339();
    insert_payment(&state, reference, "card", BASE_AMOUNT_KOBO, &paid_at, None).await;
    put_verified(
        &mock,
        reference,
        1001,
        "card",
        BASE_AMOUNT_KOBO,
        BASE_AMOUNT_KOBO,
        &paid_at,
        Some("sig-one"),
        "NGN",
    )
    .await;
    let (left, right) = tokio::join!(
        settle_reference(&state, reference, None),
        settle_reference(&state, reference, None)
    );
    assert!(left.is_ok() && right.is_ok());
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ballots WHERE status='counted'")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(count, 1);
    assert!(mock.refund_requests.lock().await.is_empty());
    server.abort();
}

#[tokio::test]
async fn card_signature_duplicate_requests_a_full_idempotent_refund() {
    let (base, mock, server) = mock_server().await;
    let state = test_state(base).await;
    let paid_at = Utc::now().to_rfc3339();
    for (reference, id) in [("poll_card_a", 2001), ("poll_card_b", 2002)] {
        insert_payment(&state, reference, "card", BASE_AMOUNT_KOBO, &paid_at, None).await;
        put_verified(
            &mock,
            reference,
            id,
            "card",
            BASE_AMOUNT_KOBO,
            BASE_AMOUNT_KOBO,
            &paid_at,
            Some("same-card-signature"),
            "NGN",
        )
        .await;
        settle_reference(&state, reference, None).await.unwrap();
    }
    let counted: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ballots WHERE status='counted'")
        .fetch_one(&state.db)
        .await
        .unwrap();
    let refunding: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ballots WHERE status='refunding'")
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert_eq!(counted, 1);
    assert_eq!(refunding, 1);
    let requests = mock.refund_requests.lock().await;
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].get("amount").is_none(),
        "full refund is requested with Paystack's full-refund semantics"
    );
    let stable_reference = requests[0]["reference"].as_str().unwrap();
    assert!(stable_reference.starts_with("rf_"));
    drop(requests);
    server.abort();
}

#[tokio::test]
async fn missing_card_signature_is_soft_and_transfer_expiry_is_hard() {
    let (base, mock, server) = mock_server().await;
    let state = test_state(base).await;
    let paid_at = Utc::now().to_rfc3339();
    for (reference, id) in [("poll_no_sig_a", 3001), ("poll_no_sig_b", 3002)] {
        insert_payment(&state, reference, "card", BASE_AMOUNT_KOBO, &paid_at, None).await;
        put_verified(
            &mock,
            reference,
            id,
            "card",
            BASE_AMOUNT_KOBO,
            BASE_AMOUNT_KOBO,
            &paid_at,
            None,
            "NGN",
        )
        .await;
        settle_reference(&state, reference, None).await.unwrap();
    }
    let counted_cards: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ballots WHERE status='counted'")
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert_eq!(counted_cards, 2);

    let expiry = (Utc::now() - ChronoDuration::minutes(1)).to_rfc3339();
    let transfer_paid = Utc::now().to_rfc3339();
    insert_payment(
        &state,
        "poll_transfer_expired",
        "transfer",
        transfer_gross_up(BASE_AMOUNT_KOBO),
        &transfer_paid,
        Some(expiry),
    )
    .await;
    put_verified(
        &mock,
        "poll_transfer_expired",
        3003,
        "bank",
        transfer_gross_up(BASE_AMOUNT_KOBO),
        transfer_gross_up(BASE_AMOUNT_KOBO),
        &transfer_paid,
        None,
        "NGN",
    )
    .await;
    settle_reference(&state, "poll_transfer_expired", None)
        .await
        .unwrap();
    let status: String = sqlx::query_scalar("SELECT status FROM ballots WHERE id=(SELECT ballot_id FROM payments WHERE reference='poll_transfer_expired')")
        .fetch_one(&state.db).await.unwrap();
    assert_eq!(status, "refunding");
    assert_eq!(mock.refund_requests.lock().await.len(), 1);
    server.abort();
}

#[tokio::test]
async fn successful_on_time_transfer_is_counted_after_provider_verification() {
    let (base, mock, server) = mock_server().await;
    let state = test_state(base).await;
    let reference = "poll_transfer_success";
    let paid_at = Utc::now().to_rfc3339();
    let requested = transfer_gross_up(BASE_AMOUNT_KOBO);
    let ballot_id = insert_payment(
        &state,
        reference,
        "transfer",
        requested,
        &paid_at,
        Some((Utc::now() + ChronoDuration::minutes(30)).to_rfc3339()),
    )
    .await;
    put_verified(
        &mock, reference, 3501, "bank", requested, requested, &paid_at, None, "NGN",
    )
    .await;
    let provider_fee = 153;
    mock.transactions.lock().await.get_mut(reference).unwrap()["fees"] = json!(provider_fee);

    settle_reference(&state, reference, None).await.unwrap();

    let (status, actual, fee): (String, i64, i64) = sqlx::query_as(
        "SELECT b.status,p.actual_amount_kobo,p.fee_kobo FROM ballots b JOIN payments p ON p.ballot_id=b.id WHERE b.id=?",
    )
    .bind(ballot_id)
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(status, "counted");
    assert_eq!(actual, requested);
    assert_eq!(fee, provider_fee);
    assert!(mock.refund_requests.lock().await.is_empty());
    server.abort();
}

#[tokio::test]
async fn early_open_settles_a_payment_made_before_the_scheduled_open() {
    let (base, mock, server) = mock_server().await;
    let mut state = test_state(base).await;
    state.config.open_polls_now = true;
    let now = Utc::now();
    sqlx::query("UPDATE elections SET open_at=?,close_at=? WHERE slug='president-2027'")
        .bind((now + ChronoDuration::days(30)).to_rfc3339())
        .bind((now + ChronoDuration::days(40)).to_rfc3339())
        .execute(&state.db)
        .await
        .unwrap();

    let reference = "poll_early_open";
    let paid_at = now.to_rfc3339();
    let ballot_id =
        insert_payment(&state, reference, "card", BASE_AMOUNT_KOBO, &paid_at, None).await;
    put_verified(
        &mock,
        reference,
        4501,
        "card",
        BASE_AMOUNT_KOBO,
        BASE_AMOUNT_KOBO,
        &paid_at,
        None,
        "NGN",
    )
    .await;

    settle_reference(&state, reference, None).await.unwrap();
    let status: String = sqlx::query_scalar("SELECT status FROM ballots WHERE id=?")
        .bind(ballot_id)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(
        status, "counted",
        "an early-open payment must settle instead of being refunded as late"
    );
    assert!(mock.refund_requests.lock().await.is_empty());
    server.abort();
}

#[tokio::test]
async fn late_mismatched_and_wrong_currency_payments_are_refunded() {
    let (base, mock, server) = mock_server().await;
    let state = test_state(base).await;
    let now = Utc::now();
    let close = (now - ChronoDuration::seconds(10)).to_rfc3339();
    sqlx::query("UPDATE elections SET close_at=? WHERE slug='president-2027'")
        .bind(close)
        .execute(&state.db)
        .await
        .unwrap();
    let late = now.to_rfc3339();
    insert_payment(&state, "poll_late", "card", BASE_AMOUNT_KOBO, &late, None).await;
    put_verified(
        &mock,
        "poll_late",
        4001,
        "card",
        BASE_AMOUNT_KOBO,
        BASE_AMOUNT_KOBO,
        &late,
        None,
        "NGN",
    )
    .await;
    settle_reference(&state, "poll_late", None).await.unwrap();

    sqlx::query("UPDATE elections SET close_at=? WHERE slug='president-2027'")
        .bind((Utc::now() + ChronoDuration::hours(1)).to_rfc3339())
        .execute(&state.db)
        .await
        .unwrap();
    let paid_at = Utc::now().to_rfc3339();
    insert_payment(
        &state,
        "poll_mismatch",
        "card",
        BASE_AMOUNT_KOBO,
        &paid_at,
        None,
    )
    .await;
    put_verified(
        &mock,
        "poll_mismatch",
        4002,
        "card",
        9_000,
        9_000,
        &paid_at,
        None,
        "NGN",
    )
    .await;
    settle_reference(&state, "poll_mismatch", None)
        .await
        .unwrap();

    insert_payment(
        &state,
        "poll_currency",
        "card",
        BASE_AMOUNT_KOBO,
        &paid_at,
        None,
    )
    .await;
    put_verified(
        &mock,
        "poll_currency",
        4003,
        "card",
        BASE_AMOUNT_KOBO,
        BASE_AMOUNT_KOBO,
        &paid_at,
        None,
        "USD",
    )
    .await;
    settle_reference(&state, "poll_currency", None)
        .await
        .unwrap();
    let refunding: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ballots WHERE status='refunding'")
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert_eq!(refunding, 3);
    assert_eq!(mock.refund_requests.lock().await.len(), 3);
    server.abort();
}

#[tokio::test]
async fn vote_initialization_keeps_candidate_out_of_provider_and_sets_transfer_total() {
    let (base, mock, server) = mock_server().await;
    let state = test_state(base).await;
    let mut headers = HeaderMap::new();
    headers.insert(
        "x-device-token",
        HeaderValue::from_static("0123456789abcdef0123456789abcdef"),
    );
    let card = VoteInitRequest {
        election: "president-2027".into(),
        candidate_party: "AA".into(),
        country_code: None,
        state_code: None,
        accepted_terms: true,
        terms_version: TERMS_VERSION.into(),
        channel: "card".into(),
    };
    let card_response = init_vote(
        State(state.clone()),
        test_peer(),
        headers.clone(),
        Json(card),
    )
    .await;
    assert_eq!(card_response.status(), StatusCode::OK);
    let card_json = response_json(card_response).await;
    assert_eq!(card_json["base_amount_kobo"], BASE_AMOUNT_KOBO);
    assert!(
        card_json["checkout_url"]
            .as_str()
            .unwrap()
            .starts_with("https://checkout.paystack.com/")
    );
    let transfer = VoteInitRequest {
        election: "president-2027".into(),
        candidate_party: "AAC".into(),
        country_code: Some("NG".into()),
        state_code: Some("LA".into()),
        accepted_terms: true,
        terms_version: TERMS_VERSION.into(),
        channel: "transfer".into(),
    };
    let transfer_response =
        init_vote(State(state.clone()), test_peer(), headers, Json(transfer)).await;
    assert_eq!(transfer_response.status(), StatusCode::OK);
    let transfer_json = response_json(transfer_response).await;
    assert_eq!(
        transfer_json["requested_amount_kobo"],
        transfer_gross_up(BASE_AMOUNT_KOBO)
    );
    assert_eq!(
        transfer_json["estimated_fee_kobo"],
        transfer_gross_up(BASE_AMOUNT_KOBO) - BASE_AMOUNT_KOBO
    );
    let requests = mock.provider_requests.lock().await;
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["amount"], "10000");
    assert_eq!(requests[0]["channels"][0], "card");
    assert!(requests[0].get("metadata").is_none());
    assert_eq!(
        requests[1]["amount"],
        transfer_gross_up(BASE_AMOUNT_KOBO).to_string()
    );
    assert!(requests[1].get("metadata").is_none());
    assert!(
        requests[0]["email"]
            .as_str()
            .unwrap()
            .ends_with("@receipts.invalid")
    );
    server.abort();
}

#[tokio::test]
async fn raw_webhook_signature_is_required_and_duplicate_event_is_idempotent() {
    let (base, mock, server) = mock_server().await;
    let state = test_state(base).await;
    let reference = "poll_webhook";
    let paid_at = Utc::now().to_rfc3339();
    insert_payment(&state, reference, "card", BASE_AMOUNT_KOBO, &paid_at, None).await;
    put_verified(
        &mock,
        reference,
        5001,
        "card",
        BASE_AMOUNT_KOBO,
        BASE_AMOUNT_KOBO,
        &paid_at,
        None,
        "NGN",
    )
    .await;
    let raw = Bytes::from(
        serde_json::to_vec(
            &json!({"event":"charge.success","data":{"reference":reference,"id":5001}}),
        )
        .unwrap(),
    );
    let bad = paystack_webhook(
        State(state.clone()),
        HeaderMap::from_iter([(
            "x-paystack-signature".parse().unwrap(),
            HeaderValue::from_static("bad"),
        )]),
        raw.clone(),
    )
    .await;
    assert_eq!(bad.status(), StatusCode::UNAUTHORIZED);
    let mut mac = HmacSha512::new_from_slice(b"sk_live_test_fixture").unwrap();
    mac.update(&raw);
    let signature = hex::encode(mac.finalize().into_bytes());
    let headers = HeaderMap::from_iter([(
        "x-paystack-signature".parse().unwrap(),
        HeaderValue::from_str(&signature).unwrap(),
    )]);
    assert_eq!(
        paystack_webhook(State(state.clone()), headers.clone(), raw.clone())
            .await
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        paystack_webhook(State(state.clone()), headers, raw)
            .await
            .status(),
        StatusCode::OK
    );
    let counted: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ballots WHERE status='counted'")
        .fetch_one(&state.db)
        .await
        .unwrap();
    let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM webhook_events")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(counted, 1);
    assert_eq!(events, 1);
    assert_eq!(state.metrics.snapshot()["duplicate_webhooks"], 1);
    server.abort();
}

#[tokio::test]
async fn rejected_transfer_is_abandoned_and_receipt_never_contains_candidate_or_payment_ids() {
    let (base, _mock, server) = mock_server().await;
    let state = test_state(base).await;
    let reference = "poll_rejected";
    let paid_at = Utc::now().to_rfc3339();
    let ballot_id = insert_payment(
        &state,
        reference,
        "transfer",
        transfer_gross_up(BASE_AMOUNT_KOBO),
        &paid_at,
        Some((Utc::now() + ChronoDuration::minutes(30)).to_rfc3339()),
    )
    .await;
    let raw = Bytes::from(
        serde_json::to_vec(
            &json!({"event":"bank.transfer.rejected","data":{"reference":reference}}),
        )
        .unwrap(),
    );
    let mut mac = HmacSha512::new_from_slice(b"sk_live_test_fixture").unwrap();
    mac.update(&raw);
    let signature = hex::encode(mac.finalize().into_bytes());
    let headers = HeaderMap::from_iter([(
        "x-paystack-signature".parse().unwrap(),
        HeaderValue::from_str(&signature).unwrap(),
    )]);
    assert_eq!(
        paystack_webhook(State(state.clone()), headers, raw)
            .await
            .status(),
        StatusCode::OK
    );
    let status: String = sqlx::query_scalar("SELECT status FROM ballots WHERE id=?")
        .bind(ballot_id)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(status, "abandoned");

    let receipt: String = sqlx::query_scalar("SELECT receipt_id FROM ballots WHERE id=?")
        .bind(ballot_id)
        .fetch_one(&state.db)
        .await
        .unwrap();
    let body = response_json(get_receipt(State(state.clone()), Path(receipt)).await).await;
    assert!(body.get("candidate").is_none());
    assert!(body.get("candidate_id").is_none());
    assert!(body.get("reference").is_none());
    assert!(body.get("payment_id").is_none());
    server.abort();
}

#[tokio::test]
async fn admin_sessions_require_cookie_and_csrf_token() {
    let (base, _, server) = mock_server().await;
    let state = test_state(base).await;
    let token = "test-admin-session-token";
    let csrf = "test-csrf-secret";
    let token_hash = hmac256("admin-session-test-key", token);
    let csrf_hash = hmac256("admin-session-test-key", csrf);
    let admin_id =
        sqlx::query("INSERT INTO admins(username,password_hash,active) VALUES('admin','hash',1)")
            .execute(&state.db)
            .await
            .unwrap()
            .last_insert_rowid();
    sqlx::query("INSERT INTO admin_sessions(token_hash,admin_id,csrf_hash,expires_at,created_at) VALUES(?,?,?,?,?)")
        .bind(token_hash).bind(admin_id).bind(csrf_hash).bind((Utc::now()+ChronoDuration::hours(1)).to_rfc3339()).bind(Utc::now().to_rfc3339())
        .execute(&state.db).await.unwrap();
    assert!(
        admin_session(&state, &HeaderMap::new(), false)
            .await
            .is_none()
    );
    let mut no_csrf = HeaderMap::new();
    no_csrf.insert(
        header::COOKIE,
        HeaderValue::from_static("polls_admin=test-admin-session-token"),
    );
    assert!(admin_session(&state, &no_csrf, true).await.is_none());
    no_csrf.insert("x-csrf-token", HeaderValue::from_static("wrong"));
    assert!(admin_session(&state, &no_csrf, true).await.is_none());
    no_csrf.insert("x-csrf-token", HeaderValue::from_static("test-csrf-secret"));
    assert!(admin_session(&state, &no_csrf, true).await.is_some());
    let paid_at = Utc::now().to_rfc3339();
    insert_payment(
        &state,
        "poll_soft_signal_a",
        "card",
        BASE_AMOUNT_KOBO,
        &paid_at,
        None,
    )
    .await;
    insert_payment(
        &state,
        "poll_soft_signal_b",
        "card",
        BASE_AMOUNT_KOBO,
        &paid_at,
        None,
    )
    .await;
    let signal_body = response_json(admin_risk_signals(State(state.clone()), no_csrf).await).await;
    assert_eq!(signal_body["signals"][0]["repeated_device_groups"], 1);
    assert_eq!(signal_body["signals"][0]["ballots_with_repeats"], 2);
    assert!(signal_body.get("device_fingerprint").is_none());
    server.abort();
}

#[tokio::test]
async fn console_created_admin_can_login_without_the_environment_hash() {
    let state = test_state("http://127.0.0.1:1".into()).await;
    let operator_id =
        sqlx::query("INSERT INTO admins(username,password_hash,active) VALUES('operator','hash',1)")
            .execute(&state.db)
            .await
            .unwrap()
            .last_insert_rowid();
    sqlx::query("INSERT INTO admin_sessions(token_hash,admin_id,csrf_hash,expires_at,created_at) VALUES(?,?,?,?,?)")
        .bind(hmac256("admin-session-test-key", "operator-session"))
        .bind(operator_id)
        .bind(hmac256("admin-session-test-key", "operator-csrf"))
        .bind((Utc::now() + ChronoDuration::hours(1)).to_rfc3339())
        .bind(Utc::now().to_rfc3339())
        .execute(&state.db)
        .await
        .unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        HeaderValue::from_static("polls_admin=operator-session"),
    );
    headers.insert("x-csrf-token", HeaderValue::from_static("operator-csrf"));

    let created = admin_create_account(
        State(state.clone()),
        headers.clone(),
        Json(CreateAdminRequest {
            username: "second-operator".into(),
            password: "a-long-enough-password-123".into(),
        }),
    )
    .await;
    assert_eq!(created.status(), StatusCode::CREATED);

    let short = admin_create_account(
        State(state.clone()),
        headers,
        Json(CreateAdminRequest {
            username: "third-operator".into(),
            password: "short".into(),
        }),
    )
    .await;
    assert_eq!(short.status(), StatusCode::BAD_REQUEST);

    let peer: SocketAddr = "127.0.0.1:4321".parse().unwrap();
    let login = admin_login(
        State(state.clone()),
        ConnectInfo(peer),
        HeaderMap::new(),
        Json(LoginRequest {
            username: "second-operator".into(),
            password: "a-long-enough-password-123".into(),
        }),
    )
    .await;
    assert_eq!(login.status(), StatusCode::OK);
    assert_eq!(response_json(login).await["ok"], true);

    let wrong = admin_login(
        State(state.clone()),
        ConnectInfo(peer),
        HeaderMap::new(),
        Json(LoginRequest {
            username: "second-operator".into(),
            password: "not-the-password-456".into(),
        }),
    )
    .await;
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

    // With the environment bootstrap removed, a database account alone still
    // satisfies the admin gate, while secrets and URLs stay environment-only.
    let mut state = state;
    state.config.admin_password_hash = None;
    assert!(state.effective_config().await.launch_gates_complete());
}

#[tokio::test]
async fn console_settings_override_environment_defaults() {
    let state = test_state("http://127.0.0.1:1".into()).await;
    assert!(state.effective_config().await.paid_polling_enabled);
    let now = Utc::now().to_rfc3339();
    sqlx::query("INSERT INTO admin_settings(key,value,updated_by,updated_at) VALUES('paid_polling_enabled','false',NULL,?)")
        .bind(&now)
        .execute(&state.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO admin_settings(key,value,updated_by,updated_at) VALUES('demo_mode','true',NULL,?)")
        .bind(&now)
        .execute(&state.db)
        .await
        .unwrap();
    let effective = state.effective_config().await;
    assert!(!effective.paid_polling_enabled);
    assert!(effective.demo_mode);
    assert!(!effective.payments_ready());
    let mut config = state.config.clone();
    assert!(!config.apply_toggle("paystack_secret", true));
}

#[tokio::test]
async fn underpaid_card_is_refunded_even_when_the_fee_would_close_the_gap() {
    let (base, mock, server) = mock_server().await;
    let state = test_state(base).await;
    let reference = "poll_underpaid";
    let paid_at = Utc::now().to_rfc3339();
    insert_payment(&state, reference, "card", BASE_AMOUNT_KOBO, &paid_at, None).await;
    put_verified(
        &mock,
        reference,
        6001,
        "card",
        9_900,
        BASE_AMOUNT_KOBO,
        &paid_at,
        Some("sig-underpaid"),
        "NGN",
    )
    .await;
    mock.transactions.lock().await.get_mut(reference).unwrap()["fees"] = json!(153);

    settle_reference(&state, reference, None).await.unwrap();

    let (status, actual): (String, i64) = sqlx::query_as(
        "SELECT b.status,p.actual_amount_kobo FROM ballots b JOIN payments p ON p.ballot_id=b.id WHERE p.reference=?",
    )
    .bind(reference)
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(status, "refunding");
    assert_eq!(actual, 9_900);
    assert_eq!(mock.refund_requests.lock().await.len(), 1);
    server.abort();
}

#[tokio::test]
async fn settled_ballot_exposes_a_paystack_derived_code_that_finds_the_receipt() {
    let (base, mock, server) = mock_server().await;
    let state = test_state(base).await;
    let reference = "poll_identity";
    let paid_at = Utc::now().to_rfc3339();
    insert_payment(&state, reference, "card", BASE_AMOUNT_KOBO, &paid_at, None).await;
    put_verified(
        &mock,
        reference,
        7001,
        "card",
        BASE_AMOUNT_KOBO,
        BASE_AMOUNT_KOBO,
        &paid_at,
        Some("sig-identity"),
        "NGN",
    )
    .await;
    settle_reference(&state, reference, None).await.unwrap();

    let code: String = sqlx::query_scalar(
        "SELECT b.vote_code FROM ballots b JOIN payments p ON p.ballot_id=b.id WHERE p.reference=?",
    )
    .bind(reference)
    .fetch_one(&state.db)
    .await
    .unwrap();
    let close_at: String =
        sqlx::query_scalar("SELECT close_at FROM elections WHERE slug='president-2027'")
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert_eq!(
        code,
        vote_code_for("card-test-key", 1, &close_at, "7001"),
        "the ballot code is derived from the verified transaction and the poll's own year"
    );
    let body = response_json(get_receipt(State(state.clone()), Path(code.clone())).await).await;
    assert_eq!(body["status"], "counted");
    assert_eq!(body["ballot_code"], code);
    assert!(body.get("candidate").is_none());
    assert!(body.get("reference").is_none());
    server.abort();
}

#[tokio::test]
async fn second_settlement_of_a_counted_ballot_never_requests_a_refund() {
    let (base, mock, server) = mock_server().await;
    let state = test_state(base).await;
    let reference = "poll_resettle";
    let paid_at = Utc::now().to_rfc3339();
    insert_payment(&state, reference, "card", BASE_AMOUNT_KOBO, &paid_at, None).await;
    put_verified(
        &mock,
        reference,
        8001,
        "card",
        BASE_AMOUNT_KOBO,
        BASE_AMOUNT_KOBO,
        &paid_at,
        Some("sig-resettle"),
        "NGN",
    )
    .await;
    for _ in 0..3 {
        settle_reference(&state, reference, None).await.unwrap();
    }
    let counted: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ballots WHERE status='counted'")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(counted, 1);
    assert!(mock.refund_requests.lock().await.is_empty());
    server.abort();
}

#[tokio::test]
async fn a_refund_that_never_reached_the_provider_is_reissued_exactly_once() {
    let (base, mock, server) = mock_server().await;
    let state = test_state(base).await;
    let reference = "poll_stranded_refund";
    let paid_at = Utc::now().to_rfc3339();
    let ballot_id =
        insert_payment(&state, reference, "card", BASE_AMOUNT_KOBO, &paid_at, None).await;
    // Settlement decided this payment could not count, committed the ballot to
    // `refund_pending`, and then the process died before the POST went out.
    sqlx::query("UPDATE ballots SET status='refund_pending',created_at=? WHERE id=?")
        .bind((Utc::now() - ChronoDuration::minutes(30)).to_rfc3339())
        .bind(ballot_id)
        .execute(&state.db)
        .await
        .unwrap();
    sqlx::query("UPDATE payments SET actual_amount_kobo=? WHERE ballot_id=?")
        .bind(BASE_AMOUNT_KOBO)
        .bind(ballot_id)
        .execute(&state.db)
        .await
        .unwrap();

    assert_eq!(sweep_unsent_refunds(&state).await.unwrap(), 1);
    assert_eq!(mock.refund_requests.lock().await.len(), 1);
    let status: String = sqlx::query_scalar("SELECT status FROM ballots WHERE id=?")
        .bind(ballot_id)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(status, "refunding");

    // The reference is recorded now, so a second sweep must not refund twice.
    assert_eq!(sweep_unsent_refunds(&state).await.unwrap(), 0);
    assert_eq!(mock.refund_requests.lock().await.len(), 1);
    assert_eq!(state.metrics.snapshot()["refunds_reissued"], 1);
    server.abort();
}

#[tokio::test]
async fn tallies_endpoint_returns_every_poll_keyed_by_slug() {
    let (base, _mock, server) = mock_server().await;
    let state = test_state(base).await;
    let body = response_json(list_tallies(State(state.clone())).await).await;
    let tallies = body["tallies"].as_object().unwrap();
    assert!(tallies.len() > 1, "every seeded poll is returned at once");
    assert_eq!(tallies["president-2027"]["total_counted"], 0);
    assert_eq!(
        tallies["president-2027"]["results"]
            .as_array()
            .unwrap()
            .len(),
        load_candidates(&state.db, 1).await.unwrap().len()
    );
    server.abort();
}

#[tokio::test]
async fn admin_endpoints_report_a_store_fault_instead_of_an_empty_queue() {
    let (base, _, server) = mock_server().await;
    let state = test_state(base).await;
    let token = "test-admin-session-token-2";
    let token_hash = hmac256("admin-session-test-key", token);
    let admin_id =
        sqlx::query("INSERT INTO admins(username,password_hash,active) VALUES('admin','hash',1)")
            .execute(&state.db)
            .await
            .unwrap()
            .last_insert_rowid();
    sqlx::query("INSERT INTO admin_sessions(token_hash,admin_id,csrf_hash,expires_at,created_at) VALUES(?,?,?,?,?)")
        .bind(token_hash).bind(admin_id).bind(hmac256("admin-session-test-key","csrf")).bind((Utc::now()+ChronoDuration::hours(1)).to_rfc3339()).bind(Utc::now().to_rfc3339())
        .execute(&state.db).await.unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        HeaderValue::from_static("polls_admin=test-admin-session-token-2"),
    );

    let healthy = admin_refunds(State(state.clone()), headers.clone()).await;
    assert_eq!(healthy.status(), StatusCode::OK);

    // Simulate the store going away under the console.
    sqlx::query("DROP TABLE payments")
        .execute(&state.db)
        .await
        .unwrap();
    let broken = admin_refunds(State(state.clone()), headers).await;
    assert_eq!(
        broken.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "a broken store must not render as an empty refund queue"
    );
    server.abort();
}

#[tokio::test]
async fn open_polls_now_opens_early_but_still_honours_the_close_deadline() {
    let (base, _mock, server) = mock_server().await;
    let mut state = test_state(base).await;
    state.config.open_polls_now = true;
    let now = Utc::now();
    sqlx::query("UPDATE elections SET open_at=?,close_at=? WHERE slug='president-2027'")
        .bind((now + ChronoDuration::days(30)).to_rfc3339())
        .bind((now + ChronoDuration::days(40)).to_rfc3339())
        .execute(&state.db)
        .await
        .unwrap();

    let row = sqlx::query_as::<_, ElectionRow>(
        "SELECT id,slug,title,region,election_date,open_at,close_at,included,roster_status,source_url,source_label,force_closed_at FROM elections WHERE slug='president-2027'",
    )
    .fetch_one(&state.db)
    .await
    .unwrap();
    let candidates = load_candidates(&state.db, row.id).await.unwrap();
    let early = public_election(&state.config, row, candidates);
    assert!(early.is_open, "OPEN_POLLS_NOW must bypass a future open_at");

    let closed = (now - ChronoDuration::seconds(10)).to_rfc3339();
    sqlx::query("UPDATE elections SET close_at=? WHERE slug='president-2027'")
        .bind(closed)
        .execute(&state.db)
        .await
        .unwrap();
    let row = sqlx::query_as::<_, ElectionRow>(
        "SELECT id,slug,title,region,election_date,open_at,close_at,included,roster_status,source_url,source_label,force_closed_at FROM elections WHERE slug='president-2027'",
    )
    .fetch_one(&state.db)
    .await
    .unwrap();
    let candidates = load_candidates(&state.db, row.id).await.unwrap();
    let late = public_election(&state.config, row, candidates);
    assert!(
        !late.is_open,
        "OPEN_POLLS_NOW must not bypass the closing deadline"
    );
    server.abort();
}

#[test]
fn demo_mode_accepts_only_a_test_key_and_still_requires_enablement() {
    let mut config = Config {
        bind: "127.0.0.1:0".into(),
        database_url: "sqlite::memory:".into(),
        public_base_url: "http://127.0.0.1:3000".into(),
        api_public_url: "http://localhost:8080".into(),
        paystack_api_base: "https://api.paystack.co".into(),
        paystack_secret: Some("sk_test_fixture".into()),
        synthetic_domain: "receipts.invalid".into(),
        device_hmac_key: Some("device".into()),
        card_fingerprint_hmac_key: Some("card".into()),
        vote_code_hmac_key: Some("card".into()),
        admin_password_hash: None,
        admin_session_hmac_key: None,
        admin_username: "admin".into(),
        trusted_proxy_hops: 1,
        cookie_secure: false,
        paid_polling_enabled: true,
        demo_mode: true,
        open_polls_now: false,
        terms_approved: false,
        fee_pass_through_confirmed: true,
        legal_review_approved: false,
        paystack_live_approved: false,
        roster_verification_approved: false,
        payment_refund_rehearsals_complete: false,
        production_domain_configured: false,
        backups_and_restore_verified: false,
        refund_reserve_ready: false,
        admin_controls_verified: false,
    };
    assert!(config.payments_ready());
    assert!(!config.launch_gates_complete());
    config.paystack_secret = Some("sk_live_fixture".into());
    assert!(!config.payments_ready());
    config.paystack_secret = Some("sk_test_fixture".into());
    config.paid_polling_enabled = false;
    assert!(!config.payments_ready());
}

#[test]
fn rate_limiter_blocks_after_the_window_limit() {
    let limits = RateLimits::default();
    assert!(limits.allow("ip:1", 2, Duration::from_secs(60)));
    assert!(limits.allow("ip:1", 2, Duration::from_secs(60)));
    assert!(!limits.allow("ip:1", 2, Duration::from_secs(60)));
    assert!(limits.allow("ip:2", 2, Duration::from_secs(60)));
}

#[tokio::test]
async fn retention_detaches_candidate_location_then_purges_payment_support_data() {
    let (base, _, server) = mock_server().await;
    let state = test_state(base).await;
    let closed = (Utc::now() - ChronoDuration::days(366)).to_rfc3339();
    sqlx::query("UPDATE elections SET close_at=?,open_at=? WHERE slug='president-2027'")
        .bind(&closed)
        .bind(&closed)
        .execute(&state.db)
        .await
        .unwrap();
    let reference = "poll_retention";
    let ballot_id =
        insert_payment(&state, reference, "card", BASE_AMOUNT_KOBO, &closed, None).await;
    sqlx::query("UPDATE ballots SET status='counted',counted_at=? WHERE id=?")
        .bind(&closed)
        .bind(ballot_id)
        .execute(&state.db)
        .await
        .unwrap();
    run_retention(&state.db).await.unwrap();
    let (candidate_id, location, consent_at, status): (
        Option<i64>,
        Option<String>,
        Option<String>,
        String,
    ) = sqlx::query_as(
        "SELECT candidate_id,location,accepted_terms_at,status FROM ballots WHERE id=?",
    )
    .bind(ballot_id)
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(candidate_id, None);
    assert_eq!(location, None);
    assert_eq!(consent_at, None);
    assert_eq!(status, "counted");
    let payment_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM payments WHERE ballot_id=?")
        .bind(ballot_id)
        .fetch_one(&state.db)
        .await
        .unwrap();
    let archive_count: i64 = sqlx::query_scalar("SELECT SUM(total) FROM tally_archives WHERE election_id=(SELECT id FROM elections WHERE slug='president-2027')").fetch_one(&state.db).await.unwrap();
    assert_eq!(payment_count, 0);
    assert_eq!(archive_count, 1);
    let receipt: String = sqlx::query_scalar("SELECT receipt_id FROM ballots WHERE id=?")
        .bind(ballot_id)
        .fetch_one(&state.db)
        .await
        .unwrap();
    let public = response_json(get_receipt(State(state.clone()), Path(receipt)).await).await;
    assert_eq!(public["status"], "counted");
    assert!(public.get("candidate_id").is_none());
    assert!(public.get("payment_id").is_none());
    server.abort();
}

#[tokio::test]
async fn retention_removes_expired_admin_sessions() {
    let (base, _, server) = mock_server().await;
    let state = test_state(base).await;
    let admin_id =
        sqlx::query("INSERT INTO admins(username,password_hash,active) VALUES('admin','hash',1)")
            .execute(&state.db)
            .await
            .unwrap()
            .last_insert_rowid();
    for (token, expires) in [
        ("expired", Utc::now() - ChronoDuration::hours(2)),
        ("live", Utc::now() + ChronoDuration::hours(2)),
    ] {
        sqlx::query("INSERT INTO admin_sessions(token_hash,admin_id,csrf_hash,expires_at,created_at) VALUES(?,?,?,?,?)")
            .bind(hmac256("admin-session-test-key", token))
            .bind(admin_id)
            .bind(hmac256("admin-session-test-key", "csrf"))
            .bind(expires.to_rfc3339())
            .bind(Utc::now().to_rfc3339())
            .execute(&state.db)
            .await
            .unwrap();
    }
    run_retention(&state.db).await.unwrap();
    let remaining: Vec<String> = sqlx::query_scalar("SELECT token_hash FROM admin_sessions")
        .fetch_all(&state.db)
        .await
        .unwrap();
    assert_eq!(remaining.len(), 1, "only the live session survives");
    server.abort();
}
