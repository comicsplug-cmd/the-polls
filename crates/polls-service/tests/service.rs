use std::sync::{Arc, Mutex};

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use polls_core::config::Config;
use polls_core::domain::{BallotStatus, Channel, RosterStatus, VoteInitRequest};
use polls_core::time::{now_unix, parse_rfc3339};
use polls_service::state::App;
use polls_service::vote::VoteInitOutcome;
use polls_service::{admin, refunds, vote, webhook, workers};
use polls_store::seed;
use serde_json::{Value, json};
use sqlx::SqlitePool;

#[derive(Clone, Debug)]
struct VerifyReply {
    status: String,
    amount: i64,
    channel: String,
    paid_at: String,
    signature: Option<String>,
    id: i64,
}

#[derive(Default)]
struct MockState {
    verify: std::collections::HashMap<String, VerifyReply>,
    refund_posts: Vec<Value>,
    refund_status: std::collections::HashMap<String, String>,
    initialize_payloads: Vec<Value>,
    next_id: i64,
}

type Shared = Arc<Mutex<MockState>>;

async fn initialize(State(state): State<Shared>, Json(payload): Json<Value>) -> Json<Value> {
    let mut guard = state.lock().unwrap();
    guard.initialize_payloads.push(payload.clone());
    let reference = payload["reference"].as_str().unwrap_or("").to_owned();
    Json(json!({
        "status": true,
        "data": { "authorization_url": format!("https://checkout.paystack.com/{reference}"), "reference": reference }
    }))
}

async fn verify(State(state): State<Shared>, Path(reference): Path<String>) -> Json<Value> {
    let mut guard = state.lock().unwrap();
    let reply = guard.verify.get(&reference).cloned().unwrap_or_else(|| {
        guard.next_id += 1;
        VerifyReply {
            status: "success".into(),
            amount: 10_000,
            channel: "card".into(),
            paid_at: chrono::DateTime::<chrono::Utc>::from_timestamp(now_unix(), 0)
                .unwrap()
                .to_rfc3339(),
            signature: Some(format!("sig-{reference}")),
            id: 9000 + guard.next_id,
        }
    });
    let mut data = json!({
        "id": reply.id,
        "reference": reference,
        "status": reply.status,
        "amount": reply.amount,
        "currency": "NGN",
        "paid_at": reply.paid_at,
        "channel": reply.channel,
        "fees": 150,
    });
    if let Some(signature) = reply.signature {
        data["authorization"] = json!({ "signature": signature });
    }
    Json(json!({ "status": true, "data": data }))
}

async fn refund_post(State(state): State<Shared>, Json(payload): Json<Value>) -> Json<Value> {
    let mut guard = state.lock().unwrap();
    guard.refund_posts.push(payload.clone());
    let reference = payload["reference"].as_str().unwrap_or("").to_owned();
    guard
        .refund_status
        .entry(reference.clone())
        .or_insert_with(|| "pending".into());
    Json(json!({ "status": true, "data": { "status": "pending", "reference": reference } }))
}

async fn refund_get(
    State(state): State<Shared>,
    Query(query): Query<std::collections::HashMap<String, String>>,
) -> Json<Value> {
    let guard = state.lock().unwrap();
    let reference = query.get("reference").cloned().unwrap_or_default();
    match guard.refund_status.get(&reference) {
        Some(status) => {
            Json(json!({ "status": true, "data": [{ "status": status, "reference": reference }] }))
        }
        None => Json(json!({ "status": true, "data": [] })),
    }
}

async fn start_mock() -> (String, Shared) {
    let state: Shared = Arc::new(Mutex::new(MockState::default()));
    let app = Router::new()
        .route("/transaction/initialize", post(initialize))
        .route("/transaction/verify/{reference}", get(verify))
        .route("/refund", post(refund_post).get(refund_get))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), state)
}

fn config(paystack_base: &str, key: &str) -> Config {
    let base = paystack_base.to_owned();
    let key = key.to_owned();
    Config::from_source(move |name| match name {
        "PUBLIC_BASE_URL" => Some("https://polls.example".into()),
        "PAYSTACK_API_BASE" => Some(base.clone()),
        "PAYSTACK_SECRET_KEY" => Some(key.clone()),
        "DEVICE_FINGERPRINT_HMAC_KEY" => Some("device-key".into()),
        "CARD_FINGERPRINT_HMAC_KEY" => Some("card-key".into()),
        "VOTE_CODE_HMAC_KEY" => Some("vote-key".into()),
        "ADMIN_PASSWORD_HASH" => {
            Some(polls_core::crypto::hash_password("a-very-strong-admin-password").unwrap())
        }
        "ADMIN_SESSION_HMAC_KEY" => Some("session-key".into()),
        "COOKIE_SECURE" => Some("true".into()),
        "PAID_POLLING_ENABLED" => Some("true".into()),
        "PAYSTACK_FEE_PASS_THROUGH_CONFIRMED" => Some("true".into()),
        "TERMS_APPROVED" => Some("true".into()),
        "LEGAL_REVIEW_APPROVED" => Some("true".into()),
        "PAYSTACK_LIVE_APPROVED" => Some("true".into()),
        "ROSTER_VERIFICATION_APPROVED" => Some("true".into()),
        "PAYMENT_REFUND_REHEARSALS_COMPLETE" => Some("true".into()),
        "PRODUCTION_DOMAIN_CONFIGURED" => Some("true".into()),
        "BACKUPS_AND_RESTORE_VERIFIED" => Some("true".into()),
        "REFUND_RESERVE_READY" => Some("true".into()),
        "ADMIN_CONTROLS_VERIFIED" => Some("true".into()),
        _ => None,
    })
}

async fn setup() -> (App, Shared, SqlitePool) {
    let (base, mock) = start_mock().await;
    let db = polls_store::connect("sqlite::memory:").await.unwrap();
    polls_store::migrate(&db).await.unwrap();
    seed::seed_elections(&db).await.unwrap();
    let cfg = config(&base, "sk_live_testkey");
    seed::seed_admin(&db, "admin", cfg.admin_password_hash.as_deref().unwrap())
        .await
        .unwrap();

    let now = now_unix();
    sqlx::query("UPDATE elections SET roster_status='ready', open_at=?, close_at=? WHERE slug='president-2027'")
        .bind(now - 3600)
        .bind(now + 3600)
        .execute(&db)
        .await
        .unwrap();
    let app = App::new(db.clone(), cfg);
    (app, mock, db)
}

fn vote_request(channel: Channel) -> VoteInitRequest {
    VoteInitRequest {
        election: "president-2027".into(),
        candidate_party: "APC".into(),
        country_code: Some("NG".into()),
        state_code: Some("LA".into()),
        accepted_terms: true,
        terms_version: polls_core::DEFAULT_TERMS_VERSION.into(),
        channel,
    }
}

#[tokio::test]
async fn card_vote_creates_checkout_and_redirects_without_sending_candidate() {
    let (app, mock, db) = setup().await;
    let outcome = vote::init_vote(
        &app,
        &vote_request(Channel::Card),
        Some("device-token-123456"),
    )
    .await
    .unwrap();
    let VoteInitOutcome { receipt_id, url } = outcome;
    assert!(url.starts_with("https://checkout.paystack.com/"));
    assert!(receipt_id.starts_with("pr_"));

    {
        let guard = mock.lock().unwrap();
        let payload = &guard.initialize_payloads[0];
        assert_eq!(payload["amount"], "10000");
        assert!(
            payload.get("channels").is_none(),
            "hosted checkout should offer every channel enabled on the Paystack account"
        );
        assert_eq!(
            payload["callback_url"],
            "https://polls.example/api/paystack/callback"
        );
        assert!(payload.get("candidate_party").is_none());
        assert!(payload.to_string().to_lowercase().find("apc").is_none());
    }

    let receipt = polls_store::ballots::find_receipt(&db, &receipt_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(receipt.status, BallotStatus::Pending);
    assert_eq!(receipt.channel, Some(Channel::Card));
}

#[tokio::test]
async fn stale_transfer_channel_still_uses_hosted_checkout_with_base_amount() {
    let (app, mock, db) = setup().await;
    let outcome = vote::init_vote(&app, &vote_request(Channel::Transfer), None)
        .await
        .unwrap();
    let VoteInitOutcome { receipt_id, url } = outcome;
    assert!(url.starts_with("https://checkout.paystack.com/"));
    {
        let guard = mock.lock().unwrap();
        let payload = &guard.initialize_payloads[0];
        assert_eq!(
            payload["amount"], "10000",
            "submit the base price; Paystack adds any pass-through fee itself"
        );
        assert!(payload.get("channels").is_none());
    }
    let receipt = polls_store::ballots::find_receipt(&db, &receipt_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(receipt.channel, Some(Channel::Card));
    assert_eq!(receipt.requested_amount_kobo, 10_000);
    assert_eq!(receipt.transfer_account_number, None);
}

#[tokio::test]
async fn hosted_checkout_settles_when_paystack_reports_grossed_up_amount() {
    let (app, mock, db) = setup().await;
    let outcome = vote::init_vote(&app, &vote_request(Channel::Card), None)
        .await
        .unwrap();
    let VoteInitOutcome { receipt_id, .. } = outcome;
    let reference: String = sqlx::query_scalar("SELECT p.reference FROM payments p JOIN ballots b ON b.id=p.ballot_id WHERE b.receipt_id=?")
        .bind(&receipt_id)
        .fetch_one(&db)
        .await
        .unwrap();
    mock.lock().unwrap().verify.insert(
        reference.clone(),
        VerifyReply {
            status: "success".into(),

            amount: 10_153,
            channel: "bank_transfer".into(),
            paid_at: chrono::DateTime::<chrono::Utc>::from_timestamp(now_unix(), 0)
                .unwrap()
                .to_rfc3339(),
            signature: None,
            id: 502,
        },
    );
    let event = json!({ "event": "charge.success", "data": { "id": 502, "reference": reference } });
    webhook::handle_event(&app, &event, now_unix())
        .await
        .unwrap();
    let receipt = polls_store::ballots::find_receipt(&db, &receipt_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(receipt.status, BallotStatus::Counted);
    let actual: Option<i64> =
        sqlx::query_scalar("SELECT actual_amount_kobo FROM payments WHERE reference=?")
            .bind(&reference)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(actual, Some(10_153));
    assert!(mock.lock().unwrap().refund_posts.is_empty());
}

#[tokio::test]
async fn hosted_checkout_underpayment_is_refunded() {
    let (app, mock, db) = setup().await;
    let outcome = vote::init_vote(&app, &vote_request(Channel::Card), None)
        .await
        .unwrap();
    let VoteInitOutcome { receipt_id, .. } = outcome;
    let reference: String = sqlx::query_scalar("SELECT p.reference FROM payments p JOIN ballots b ON b.id=p.ballot_id WHERE b.receipt_id=?")
        .bind(&receipt_id)
        .fetch_one(&db)
        .await
        .unwrap();
    mock.lock().unwrap().verify.insert(
        reference.clone(),
        VerifyReply {
            status: "success".into(),
            amount: 9_999,
            channel: "card".into(),
            paid_at: chrono::DateTime::<chrono::Utc>::from_timestamp(now_unix(), 0)
                .unwrap()
                .to_rfc3339(),
            signature: Some("underpaid-card".into()),
            id: 503,
        },
    );
    let event = json!({ "event": "charge.success", "data": { "id": 503, "reference": reference } });
    webhook::handle_event(&app, &event, now_unix())
        .await
        .unwrap();
    let receipt = polls_store::ballots::find_receipt(&db, &receipt_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(receipt.status, BallotStatus::Refunding);
    assert_eq!(receipt.vote_code, None);
    assert_eq!(mock.lock().unwrap().refund_posts.len(), 1);
}

#[tokio::test]
async fn webhook_settles_once_and_exposes_ballot_code() {
    let (app, mock, db) = setup().await;
    let outcome = vote::init_vote(&app, &vote_request(Channel::Card), None)
        .await
        .unwrap();
    let VoteInitOutcome { receipt_id, .. } = outcome;
    let reference: String = sqlx::query_scalar("SELECT p.reference FROM payments p JOIN ballots b ON b.id=p.ballot_id WHERE b.receipt_id=?")
        .bind(&receipt_id)
        .fetch_one(&db)
        .await
        .unwrap();

    let event = json!({ "event": "charge.success", "data": { "id": 501, "reference": reference } });
    webhook::handle_event(&app, &event, now_unix())
        .await
        .unwrap();
    let receipt = polls_store::ballots::find_receipt(&db, &receipt_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(receipt.status, BallotStatus::Counted);
    let code = receipt.vote_code.as_deref().unwrap();
    assert!(
        code.starts_with("TP"),
        "code starts with cycle prefix: {code}"
    );
    assert_eq!(code.len(), 22);

    webhook::handle_event(&app, &event, now_unix())
        .await
        .unwrap();
    let tally = polls_store::tallies::load_tally(&db, 1, "President of Nigeria")
        .await
        .unwrap();
    assert_eq!(tally.total_counted, 1);
    assert!(mock.lock().unwrap().refund_posts.is_empty());

    let by_code = polls_store::ballots::find_receipt(&db, receipt.vote_code.as_deref().unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(by_code.receipt_id, receipt_id);
}

#[tokio::test]
async fn late_payment_is_refunded_once() {
    let (app, mock, db) = setup().await;
    let outcome = vote::init_vote(&app, &vote_request(Channel::Card), None)
        .await
        .unwrap();
    let VoteInitOutcome { receipt_id, .. } = outcome;
    let reference: String = sqlx::query_scalar("SELECT p.reference FROM payments p JOIN ballots b ON b.id=p.ballot_id WHERE b.receipt_id=?")
        .bind(&receipt_id)
        .fetch_one(&db)
        .await
        .unwrap();

    let late = parse_rfc3339("2027-01-06T10:00:00+01:00").unwrap();
    mock.lock().unwrap().verify.insert(
        reference.clone(),
        VerifyReply {
            status: "success".into(),
            amount: 10_000,
            channel: "card".into(),
            paid_at: chrono::DateTime::<chrono::Utc>::from_timestamp(late, 0)
                .unwrap()
                .to_rfc3339(),
            signature: Some("late-card".into()),
            id: 700,
        },
    );
    let event = json!({ "event": "charge.success", "data": { "id": 700, "reference": reference } });
    webhook::handle_event(&app, &event, now_unix())
        .await
        .unwrap();
    let receipt = polls_store::ballots::find_receipt(&db, &receipt_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(receipt.status, BallotStatus::Refunding);
    assert_eq!(receipt.vote_code, None);
    assert_eq!(mock.lock().unwrap().refund_posts.len(), 1);

    webhook::handle_event(&app, &event, now_unix())
        .await
        .unwrap();
    workers::run_cycle(&app, now_unix()).await.unwrap();
    assert_eq!(mock.lock().unwrap().refund_posts.len(), 1);
}

#[tokio::test]
async fn concurrent_refund_retry_sends_one_provider_request() {
    let (app, mock, db) = setup().await;
    let outcome = vote::init_vote(&app, &vote_request(Channel::Card), None)
        .await
        .unwrap();
    let VoteInitOutcome { receipt_id, .. } = outcome;
    let reference: String = sqlx::query_scalar("SELECT p.reference FROM payments p JOIN ballots b ON b.id=p.ballot_id WHERE b.receipt_id=?")
        .bind(&receipt_id)
        .fetch_one(&db)
        .await
        .unwrap();
    let late = parse_rfc3339("2027-01-06T10:00:00+01:00").unwrap();
    mock.lock().unwrap().verify.insert(
        reference.clone(),
        VerifyReply {
            status: "success".into(),
            amount: 10_000,
            channel: "card".into(),
            paid_at: chrono::DateTime::<chrono::Utc>::from_timestamp(late, 0)
                .unwrap()
                .to_rfc3339(),
            signature: None,
            id: 701,
        },
    );

    let event = json!({ "event": "charge.success", "data": { "id": 701, "reference": reference } });
    webhook::handle_event(&app, &event, now_unix())
        .await
        .unwrap();

    sqlx::query("UPDATE payments SET refund_status=NULL, refund_reference=NULL, refund_amount_kobo=NULL WHERE reference=?")
        .bind(&reference)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE ballots SET status='refund_pending' WHERE receipt_id=?")
        .bind(&receipt_id)
        .execute(&db)
        .await
        .unwrap();
    mock.lock().unwrap().refund_posts.clear();
    let before = mock.lock().unwrap().refund_posts.len();
    let (a, b) = tokio::join!(
        refunds::retry_full_refund(&app, &receipt_id, now_unix()),
        refunds::retry_full_refund(&app, &receipt_id, now_unix()),
    );
    assert!(
        a.is_ok() ^ b.is_ok(),
        "exactly one caller claims the refund: {a:?} / {b:?}"
    );
    assert_eq!(mock.lock().unwrap().refund_posts.len(), before + 1);
}

#[tokio::test]
async fn admin_login_session_csrf_and_disable() {
    let (app, _mock, _db) = setup().await;
    assert!(admin::login(&app, "admin", "wrong-password").await.is_err());
    let login = admin::login(&app, "admin", "a-very-strong-admin-password")
        .await
        .unwrap();
    let session = admin::authenticate(&app, &login.token, Some(&login.csrf_token), true)
        .await
        .unwrap();
    assert_eq!(session.username, "admin");
    assert!(
        admin::authenticate(&app, &login.token, Some("wrong-csrf"), true)
            .await
            .is_err()
    );
    assert!(
        admin::authenticate(&app, &login.token, None, false)
            .await
            .is_ok()
    );

    admin::set_setting(&app, &session, "paid_polling_enabled", false)
        .await
        .unwrap();
    assert!(
        admin::set_setting(&app, &session, "not_a_key", true)
            .await
            .is_err()
    );
    let snapshot = admin::settings_snapshot(&app).await.unwrap();
    let paid = snapshot
        .iter()
        .find(|s| s.key == "paid_polling_enabled")
        .unwrap();
    assert!(!paid.enabled);
    assert_eq!(paid.source, "console");

    let second_id = admin::create_account(&app, &session, "ops", "another-very-strong-password")
        .await
        .unwrap();
    let ops_login = admin::login(&app, "ops", "another-very-strong-password")
        .await
        .unwrap();
    let ops_session =
        admin::authenticate(&app, &ops_login.token, Some(&ops_login.csrf_token), false)
            .await
            .unwrap();
    admin::set_account_active(&app, &ops_session, session.admin_id, false)
        .await
        .unwrap();
    assert!(
        admin::authenticate(&app, &login.token, None, false)
            .await
            .is_err()
    );
    assert!(
        admin::set_account_active(&app, &ops_session, second_id, false)
            .await
            .is_err(),
        "last active admin cannot be disabled"
    );
}

#[tokio::test]
async fn worker_cycle_expires_stale_and_settles_pending() {
    let (app, mock, db) = setup().await;

    let now = now_unix();
    let old = now - 7200;
    let election_id: i64 =
        sqlx::query_scalar("SELECT id FROM elections WHERE slug='president-2027'")
            .fetch_one(&db)
            .await
            .unwrap();
    let candidate_id: i64 =
        sqlx::query_scalar("SELECT id FROM candidates WHERE election_id=? AND party='APC'")
            .bind(election_id)
            .fetch_one(&db)
            .await
            .unwrap();
    polls_store::ballots::create_checkout(
        &db,
        &polls_store::ballots::NewCheckout {
            receipt_id: "pr_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            reference: "poll_stale_ref",
            election_id,
            candidate_id,
            location: None,
            accepted_terms_version: polls_core::DEFAULT_TERMS_VERSION,
            accepted_terms_at: old,
            device_fingerprint: None,
            channel: Channel::Card,
            base_amount_kobo: 10_000,
            requested_amount_kobo: 10_000,
            transfer_expires_at: None,
            support_purge_at: now,
            created_at: old,
        },
    )
    .await
    .unwrap();

    let outcome = vote::init_vote(&app, &vote_request(Channel::Card), None)
        .await
        .unwrap();
    let VoteInitOutcome { receipt_id, .. } = outcome;
    let reference: String = sqlx::query_scalar("SELECT p.reference FROM payments p JOIN ballots b ON b.id=p.ballot_id WHERE b.receipt_id=?")
        .bind(&receipt_id)
        .fetch_one(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE ballots SET created_at=? WHERE receipt_id=?")
        .bind(now - 600)
        .bind(&receipt_id)
        .execute(&db)
        .await
        .unwrap();
    mock.lock().unwrap().verify.insert(
        reference.clone(),
        VerifyReply {
            status: "success".into(),
            amount: 10_000,
            channel: "card".into(),
            paid_at: chrono::DateTime::<chrono::Utc>::from_timestamp(now, 0)
                .unwrap()
                .to_rfc3339(),
            signature: Some("reconcile-card".into()),
            id: 702,
        },
    );
    let report = workers::run_cycle(&app, now).await.unwrap();
    assert_eq!(report.expired, 1);
    let stale = polls_store::ballots::find_receipt(&db, "pr_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stale.status, BallotStatus::Abandoned);
    let reconciled = polls_store::ballots::find_receipt(&db, &receipt_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reconciled.status, BallotStatus::Counted);
}

#[tokio::test]
async fn vote_init_rejects_closed_or_wrong_terms_and_roster_pending() {
    let (app, _mock, db) = setup().await;
    let mut req = vote_request(Channel::Card);
    req.terms_version = "old".into();
    assert!(matches!(
        vote::init_vote(&app, &req, None).await,
        Err(polls_service::ServiceError::Validation(_))
    ));

    let mut req = vote_request(Channel::Card);
    req.candidate_party = "NOPE".into();
    assert!(matches!(
        vote::init_vote(&app, &req, None).await,
        Err(polls_service::ServiceError::Validation(_))
    ));

    sqlx::query("UPDATE elections SET roster_status='pending_qa' WHERE slug='president-2027'")
        .execute(&db)
        .await
        .unwrap();
    assert!(matches!(
        vote::init_vote(&app, &vote_request(Channel::Card), None).await,
        Err(polls_service::ServiceError::Conflict(_))
    ));
    let _: RosterStatus = RosterStatus::Ready;
}
