//! The Polls API.
//!
//! This file is the crate root only: module wiring, the router, process
//! startup, and the test suite. Everything else lives in the module that owns
//! it. Leaf modules import their siblings explicitly; only this root globs,
//! because assembling the router is the one place that names everything.
//!
//!   config    environment parsing and the launch gates
//!   state     the shared `AppState` and the in-process rate limiter
//!   models    request/response DTOs and the row types `sqlx` decodes into
//!   db        pool construction, seeding, and the admin audit trail
//!   util      small pure helpers: money, dates, HMAC, vote codes
//!   routes    HTTP surface, split public vs. vote
//!   payments  Paystack init/verify/webhook/settlement and refunds
//!   admin     the operator console endpoints
//!   workers   the retention and reconciliation background loops

mod admin;
mod config;
mod db;
mod error;
mod models;
mod payments;
mod prelude;
mod routes;
mod state;
mod util;
mod workers;

use prelude::*;

use admin::*;
use config::Config;
use db::*;
use routes::public::*;
use routes::vote::*;
use state::*;
use util::*;
use workers::*;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_target(false)
        .init();
    // `--hash-password` turns an operator-supplied password into the Argon2 PHC
    // string that `ADMIN_PASSWORD_HASH` expects. The password is read from stdin
    // so it never lands in shell history or the process list.
    if env::args().nth(1).as_deref() == Some("--hash-password") {
        return hash_password_command();
    }
    let config = Config::from_env();
    if config.database_url.starts_with("sqlite://./server/data/") {
        std::fs::create_dir_all("./server/data")?;
    }
    let db = connect_db(&config.database_url).await?;
    sqlx::migrate!("./migrations").run(&db).await?;
    seed_elections(&db).await?;
    seed_admin(&db, &config).await?;

    let state = AppState {
        db,
        http: Client::builder().timeout(Duration::from_secs(15)).build()?,
        config: config.clone(),
        limits: RateLimits::default(),
    };
    let cors_origin = HeaderValue::from_str(config.public_base_url.trim_end_matches('/'))?;
    let cors = CorsLayer::new()
        .allow_origin(cors_origin)
        .allow_credentials(true)
        .allow_methods([axum::http::Method::GET, axum::http::Method::POST])
        .allow_headers([
            header::CONTENT_TYPE,
            header::AUTHORIZATION,
            "x-csrf-token".parse().unwrap(),
            "x-device-token".parse().unwrap(),
        ]);

    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/health/ready", get(health_ready))
        .route("/api/config", get(public_config))
        .route("/api/terms", get(terms))
        .route("/api/elections", get(list_elections))
        .route("/api/elections/{slug}", get(get_election))
        .route("/api/elections/{slug}/tally", get(get_tally))
        .route("/api/vote/init", post(init_vote))
        .route("/api/receipt/{receipt_id}", get(get_receipt))
        .route("/api/paystack/webhook", post(paystack_webhook))
        .route("/api/paystack/callback", get(paystack_callback))
        .route("/api/admin/login", post(admin_login))
        .route("/api/admin/logout", post(admin_logout))
        .route("/api/admin/refunds", get(admin_refunds))
        .route("/api/admin/overview", get(admin_overview))
        .route("/api/admin/risk-signals", get(admin_risk_signals))
        .route("/api/admin/lookup", post(admin_lookup))
        .route("/api/admin/refund", post(admin_refund))
        .route("/api/admin/refund-check", post(admin_refund_check))
        .route("/api/admin/force-close", post(admin_force_close))
        .layer(RequestBodyLimitLayer::new(64 * 1024))
        .layer(cors)
        .with_state(state.clone());

    tokio::spawn(retention_worker(state.clone()));
    let address: SocketAddr = config.bind.parse()?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    info!("The Polls API listening on {}", address);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("install Ctrl+C handler");
    };
    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("install signal handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = terminate => {}, }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The bin target never names these directly; the tests do.
    use crate::models::*;
    use crate::payments::*;
    use axum::{extract::Query, routing::get};
    use sqlx::sqlite::SqlitePoolOptions;
    use std::{collections::HashMap, sync::Arc};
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

    async fn mock_charge(
        State(mock): State<MockPaystack>,
        Json(value): Json<Value>,
    ) -> Json<Value> {
        mock.provider_requests.lock().await.push(value.clone());
        let expiry = value
            .pointer("/bank_transfer/account_expires_at")
            .cloned()
            .unwrap_or(Value::Null);
        Json(
            json!({"status":true,"data":{"reference":value["reference"],"display_text":"Transfer exact amount","bank":{"name":"Test Bank","account_expires_at":expiry},"account_number":"0123456789","account_name":"Paystack temporary account"}}),
        )
    }

    async fn mock_refund(
        State(mock): State<MockPaystack>,
        Json(value): Json<Value>,
    ) -> Json<Value> {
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
            config: Config {
                bind: "127.0.0.1:0".into(),
                database_url: "sqlite::memory:".into(),
                public_base_url: "https://polls.example.test".into(),
                api_public_url: "https://api.polls.example.test".into(),
                paystack_api_base: api_base,
                paystack_secret: Some("sk_live_test_fixture".into()),
                synthetic_domain: "receipts.invalid".into(),
                device_hmac_key: Some("device-test-key".into()),
                card_fingerprint_hmac_key: Some("card-test-key".into()),
                admin_password_hash: Some("test-hash".into()),
                admin_session_hmac_key: Some("admin-session-test-key".into()),
                admin_username: "admin".into(),
                cookie_secure: true,
                paid_polling_enabled: true,
                demo_mode: false,
                fee_pass_through_confirmed: true,
                legal_review_approved: true,
                paystack_live_approved: true,
                roster_verification_approved: true,
                payment_refund_rehearsals_complete: true,
                production_domain_configured: true,
                backups_and_restore_verified: true,
                refund_reserve_ready: true,
                admin_controls_verified: true,
            },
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
        let candidate_id: i64 = sqlx::query_scalar(
            "SELECT id FROM candidates WHERE election_id=? ORDER BY party LIMIT 1",
        )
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

        let code = vote_code_for("card-test-key", 1, "123456789");
        assert!(normalize_public_ref(&code).is_some());
        assert!(normalize_public_ref(&code.to_lowercase()).is_some());
        assert_eq!(normalize_public_ref("TP26-1234567-12345678"), None);
        assert_eq!(normalize_public_ref("TP27-12345678-12345678"), None);
        assert_ne!(vote_code_for("card-test-key", 2, "123456789"), code);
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
        let counted: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM ballots WHERE status='counted'")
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
        let card_response = init_vote(State(state.clone()), headers.clone(), Json(card)).await;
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
        let transfer_response = init_vote(State(state.clone()), headers, Json(transfer)).await;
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
        let counted: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM ballots WHERE status='counted'")
                .fetch_one(&state.db)
                .await
                .unwrap();
        let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM webhook_events")
            .fetch_one(&state.db)
            .await
            .unwrap();
        assert_eq!(counted, 1);
        assert_eq!(events, 1);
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
        let admin_id = sqlx::query(
            "INSERT INTO admins(username,password_hash,active) VALUES('admin','hash',1)",
        )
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
        let signal_body =
            response_json(admin_risk_signals(State(state.clone()), no_csrf).await).await;
        assert_eq!(signal_body["signals"][0]["repeated_device_groups"], 1);
        assert_eq!(signal_body["signals"][0]["ballots_with_repeats"], 2);
        assert!(signal_body.get("device_fingerprint").is_none());
        server.abort();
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
        assert_eq!(code, vote_code_for("card-test-key", 1, "7001"));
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
        let counted: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM ballots WHERE status='counted'")
                .fetch_one(&state.db)
                .await
                .unwrap();
        assert_eq!(counted, 1);
        assert!(mock.refund_requests.lock().await.is_empty());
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
            admin_password_hash: None,
            admin_session_hmac_key: None,
            admin_username: "admin".into(),
            cookie_secure: false,
            paid_polling_enabled: true,
            demo_mode: true,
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
        let payment_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM payments WHERE ballot_id=?")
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
}
