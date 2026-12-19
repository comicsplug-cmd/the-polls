//! Router-level integration tests for the public site, JSON API, Paystack
//! endpoints and the admin console. Requests go through the real Axum router
//! (middleware, extractors, headers, forms) with only Paystack mocked.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Request, StatusCode, header};
use axum::response::Response;
use axum::routing::post;
use http_body_util::BodyExt;
use polls_core::config::Config;
use polls_core::crypto::{hash_password, hmac512_hex};
use polls_service::App;
use polls_store::seed;
use polls_web::build_router;
use polls_web::state::WebState;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower::ServiceExt;

const ADMIN_USER: &str = "admin";
const ADMIN_PASSWORD: &str = "a-very-strong-admin-password";
const TERMS: &str = "2026-12-18";

fn admin_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| hash_password(ADMIN_PASSWORD).expect("hash test password"))
}

#[derive(Default)]
struct MockState {
    initialize_payloads: Vec<Value>,
    charge_payloads: Vec<Value>,
    initialize_auth: Vec<String>,
    charge_auth: Vec<String>,
    balance_keys: Vec<String>,
    google_codes: HashMap<String, String>,
}

type Shared = Arc<Mutex<MockState>>;

async fn initialize(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Json<Value> {
    {
        let mut guard = state.lock().unwrap();
        guard.initialize_payloads.push(payload.clone());
        guard.initialize_auth.push(
            headers
                .get("authorization")
                .and_then(|value| value.to_str().ok())
                .unwrap_or("")
                .to_owned(),
        );
    }
    let reference = payload["reference"].as_str().unwrap_or("").to_owned();
    Json(json!({
        "status": true,
        "data": {
            "authorization_url": format!("https://checkout.paystack.com/{reference}"),
            "reference": reference
        }
    }))
}

async fn balance(State(state): State<Shared>, headers: HeaderMap) -> (StatusCode, Json<Value>) {
    let key = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .trim_start_matches("Bearer ")
        .to_owned();
    state.lock().unwrap().balance_keys.push(key.clone());
    if key.starts_with("sk_live_") || key.starts_with("sk_test_") {
        (
            StatusCode::OK,
            Json(json!({ "status": true, "message": "Balances retrieved", "data": [] })),
        )
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "status": false, "message": "Invalid key" })),
        )
    }
}

async fn google_token(
    State(state): State<Shared>,
    axum::extract::Form(form): axum::extract::Form<HashMap<String, String>>,
) -> Json<Value> {
    let code = form.get("code").cloned().unwrap_or_default();
    let token = state
        .lock()
        .unwrap()
        .google_codes
        .get(&code)
        .cloned()
        .unwrap_or_else(|| format!("tok-{code}"));
    Json(json!({ "access_token": token, "token_type": "Bearer", "expires_in": 3600 }))
}

async fn google_userinfo(State(_state): State<Shared>, headers: HeaderMap) -> Json<Value> {
    let token = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .trim_start_matches("Bearer ")
        .to_owned();
    match token.as_str() {
        "tok-owner" => {
            Json(json!({ "email": "owner@example.com", "email_verified": true, "name": "Owner" }))
        }
        "tok-unverified" => Json(json!({ "email": "owner@example.com", "email_verified": false })),
        _ => Json(json!({ "email": "stranger@example.com", "email_verified": true })),
    }
}

async fn charge(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Json<Value> {
    {
        let mut guard = state.lock().unwrap();
        guard.charge_payloads.push(payload.clone());
        guard.charge_auth.push(
            headers
                .get("authorization")
                .and_then(|value| value.to_str().ok())
                .unwrap_or("")
                .to_owned(),
        );
    }
    let reference = payload["reference"].as_str().unwrap_or("").to_owned();
    let expires = polls_core::time::now_unix() + 3600;
    let expires_at = chrono::DateTime::<chrono::Utc>::from_timestamp(expires, 0)
        .unwrap()
        .to_rfc3339();
    Json(json!({
        "status": true,
        "data": {
            "reference": reference,
            "bank": { "name": "Test Bank" },
            "account_name": "THE POLLS",
            "account_number": "0123456789",
            "account_expires_at": expires_at,
            "display_text": "Transfer the exact amount before it expires."
        }
    }))
}

async fn start_mock() -> (String, Shared) {
    let state: Shared = Arc::new(Mutex::new(MockState::default()));
    let app = Router::new()
        .route("/transaction/initialize", post(initialize))
        .route("/charge", post(charge))
        .route("/balance", axum::routing::get(balance))
        .route("/token", post(google_token))
        .route("/userinfo", axum::routing::get(google_userinfo))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), state)
}

struct TestEnv {
    router: Router,
    db: SqlitePool,
    mock: Shared,
    base: String,
}

async fn setup() -> TestEnv {
    setup_with(&[]).await
}

/// Demo-mode configuration: Paystack test key, payments ready, every poll that
/// is `included` in the seed is open. Individual tests override single keys.
async fn setup_with(overrides: &[(&str, &str)]) -> TestEnv {
    let (base, mock) = start_mock().await;
    let mut pairs: HashMap<String, String> = HashMap::from([
        ("PUBLIC_BASE_URL".into(), "https://polls.example".into()),
        ("PAYSTACK_API_BASE".into(), base.clone()),
        ("PAYSTACK_SECRET_KEY".into(), "sk_test_webkey".into()),
        ("DEVICE_FINGERPRINT_HMAC_KEY".into(), "device-key".into()),
        ("CARD_FINGERPRINT_HMAC_KEY".into(), "card-key".into()),
        ("VOTE_CODE_HMAC_KEY".into(), "vote-key".into()),
        ("ADMIN_USERNAME".into(), ADMIN_USER.into()),
        ("ADMIN_PASSWORD_HASH".into(), admin_hash().to_owned()),
        ("ADMIN_SESSION_HMAC_KEY".into(), "session-key".into()),
        ("COOKIE_SECURE".into(), "true".into()),
        ("PAID_POLLING_ENABLED".into(), "true".into()),
        ("PAYSTACK_FEE_PASS_THROUGH_CONFIRMED".into(), "true".into()),
        ("DEMO_MODE".into(), "true".into()),
    ]);
    for (key, value) in overrides {
        pairs.insert((*key).to_owned(), (*value).to_owned());
    }
    let cfg = Config::from_source(move |name| pairs.get(name).cloned());
    cfg.validate().expect("valid test config");

    let db = polls_store::connect("sqlite::memory:").await.unwrap();
    polls_store::migrate(&db).await.unwrap();
    seed::seed_elections(&db).await.unwrap();
    seed::seed_admin(&db, &cfg.admin_username, admin_hash())
        .await
        .unwrap();

    let app = Arc::new(App::new(db.clone(), cfg));
    let state = WebState::new(app);
    let router = build_router(state);
    TestEnv {
        router,
        db,
        mock,
        base,
    }
}

async fn send(env: &TestEnv, request: Request<Body>) -> Response {
    env.router.clone().oneshot(request).await.unwrap()
}

async fn get(env: &TestEnv, uri: &str) -> Response {
    let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
    send(env, request).await
}

async fn get_with(env: &TestEnv, uri: &str, headers: &[(&str, &str)]) -> Response {
    let mut builder = Request::builder().uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    send(env, builder.body(Body::empty()).unwrap()).await
}

async fn post_form(env: &TestEnv, uri: &str, body: &str) -> Response {
    post_form_with(env, uri, body, &[]).await
}

async fn post_form_with(
    env: &TestEnv,
    uri: &str,
    body: &str,
    headers: &[(&str, &str)],
) -> Response {
    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = builder.body(Body::from(body.to_owned())).unwrap();
    send(env, request).await
}

async fn post_json(env: &TestEnv, uri: &str, body: Value) -> Response {
    let request = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    send(env, request).await
}

async fn post_raw(env: &TestEnv, uri: &str, body: &str, headers: &[(&str, &str)]) -> Response {
    let mut builder = Request::builder().method("POST").uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    send(env, builder.body(Body::from(body.to_owned())).unwrap()).await
}

async fn read(response: Response) -> (StatusCode, HeaderMap, String) {
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

fn header_value<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
}

fn assert_security_headers(headers: &HeaderMap) {
    let csp = header_value(headers, "content-security-policy");
    assert!(csp.contains("default-src 'self'"), "CSP missing: {csp}");
    assert!(csp.contains("script-src 'self'"));
    assert!(csp.contains("frame-ancestors 'none'"));
    assert!(
        !csp.contains("unsafe-inline"),
        "CSP must not allow inline code"
    );
    assert_eq!(header_value(headers, "x-content-type-options"), "nosniff");
    assert_eq!(header_value(headers, "x-frame-options"), "DENY");
    assert_eq!(header_value(headers, "referrer-policy"), "no-referrer");
    assert!(header_value(headers, "strict-transport-security").contains("max-age=31536000"));
    assert_eq!(
        header_value(headers, "cross-origin-opener-policy"),
        "same-origin"
    );
    assert!(header_value(headers, "permissions-policy").contains("camera=()"));
}

fn assert_page_shell(body: &str) {
    assert!(body.contains("<html lang=\"en\""), "missing lang attribute");
    assert!(body.contains("class=\"skip-link\" href=\"#main-content\""));
    assert!(body.contains("id=\"main-content\""));
    assert!(body.contains("<script src=\"/assets/app.js\" defer></script>"));
    assert_eq!(
        body.matches("<script src=\"/assets/app.js\" defer></script>")
            .count(),
        1,
        "the deferred external script must appear once"
    );
    assert!(
        body.matches("<script").count() <= 2,
        "only the external script and one JSON-LD data block may appear"
    );
    assert!(
        !body.contains(" style=\""),
        "inline styles break the strict CSP"
    );
    assert!(
        !body.contains("<style"),
        "inline style blocks break the strict CSP"
    );
}

fn count_tag(body: &str, open: &str) -> usize {
    body.matches(open).count()
}

fn extract_admin_cookie(headers: &HeaderMap) -> String {
    let joined = headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>()
        .join("\n");
    let start = joined.find("polls_admin=").expect("admin cookie set");
    let rest = &joined[start + "polls_admin=".len()..];
    let end = rest.find(';').unwrap_or(rest.len());
    format!("polls_admin={}", &rest[..end])
}

fn extract_csrf(body: &str) -> String {
    let needle = "name=\"_csrf\" value=\"";
    let start = body.find(needle).expect("csrf field present") + needle.len();
    let rest = &body[start..];
    let end = rest.find('"').unwrap();
    rest[..end].to_owned()
}

async fn login(env: &TestEnv) -> (String, String) {
    let response = post_form(
        env,
        "/admin/login",
        &format!("username={ADMIN_USER}&password={ADMIN_PASSWORD}"),
    )
    .await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let cookie = extract_admin_cookie(&headers);
    let response = get_with(env, "/admin", &[("cookie", &cookie)]).await;
    let (status, _, body) = read(response).await;
    assert_eq!(status, StatusCode::OK);
    let csrf = extract_csrf(&body);
    (cookie, csrf)
}

async fn create_checkout(env: &TestEnv, channel: &str) -> Value {
    let response = post_json(
        env,
        "/api/vote/init",
        json!({
            "election": "president-2027",
            "candidate_party": "APC",
            "country_code": "NG",
            "state_code": "LA",
            "accepted_terms": true,
            "terms_version": TERMS,
            "channel": channel,
        }),
    )
    .await;
    let (status, _, body) = read(response).await;
    assert_eq!(status, StatusCode::OK, "checkout failed: {body}");
    serde_json::from_str(&body).unwrap()
}

#[tokio::test]
async fn public_pages_render_with_security_headers_and_one_h1() {
    let env = setup().await;
    let pages = [
        "/",
        "/federal",
        "/state",
        "/election/president-2027",
        "/find",
        "/method",
        "/privacy",
        "/terms",
        "/archive",
    ];
    for uri in pages {
        let response = get(&env, uri).await;
        let (status, headers, body) = read(response).await;
        assert_eq!(status, StatusCode::OK, "{uri} status");
        assert_security_headers(&headers);
        assert!(
            header_value(&headers, "content-type").starts_with("text/html"),
            "{uri} content type"
        );
        assert_eq!(header_value(&headers, "cache-control"), "no-store", "{uri}");
        assert_page_shell(&body);
        assert_eq!(
            count_tag(&body, "<h1"),
            1,
            "{uri} should have exactly one h1"
        );
        assert!(
            body.contains("rel=\"canonical\" href=\"https://polls.example"),
            "{uri} canonical URL"
        );
        assert!(body.contains("og:title"), "{uri} social metadata");
        if uri == "/find" {
            assert!(
                body.contains("name=\"robots\" content=\"noindex"),
                "{uri} lookup page is noindex"
            );
        } else {
            assert!(
                body.contains("name=\"robots\" content=\"index, follow, max-image-preview:large\""),
                "{uri} indexable robots meta"
            );
            assert!(
                body.contains("application/ld+json") && body.contains("\"@type\":\"WebSite\""),
                "{uri} JSON-LD structured data"
            );
        }
    }
}

#[tokio::test]
async fn home_shows_demo_banner_open_polls_and_state_finder() {
    let env = setup().await;
    let (_, _, body) = read(get(&env, "/").await).await;
    assert!(body.contains("TEST MODE"));
    assert!(body.contains("President of Nigeria"));
    assert!(body.contains("POLL WINDOW OPEN"));
    assert!(body.contains("Find your state"));
    assert!(body.contains("data-tally-poll"));
    assert!(body.contains("Vote now"));
    assert!(body.contains("Not INEC"));
}

#[tokio::test]
async fn state_page_filters_by_search_query() {
    let env = setup().await;
    let (status, _, body) = read(get(&env, "/state?q=lagos").await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Lagos"));
    assert!(body.contains("Clear the search") || body.contains("Governorship"));

    let (status, _, body) = read(get(&env, "/state?q=zzzzzz").await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("No governorship race matches that search"));
}

#[tokio::test]
async fn election_page_renders_ballot_form_and_candidate_roster() {
    let env = setup().await;
    let (status, headers, body) = read(get(&env, "/election/president-2027").await).await;
    assert_eq!(status, StatusCode::OK);
    assert_security_headers(&headers);
    assert!(body.contains("President of Nigeria"));
    assert!(body.contains("Choose one ticket"));
    assert!(body.contains("action=\"/vote\""));
    assert!(body.contains("name=\"candidate_party\""));
    assert!(!body.contains("value=\"card\""));
    assert!(body.contains("Pay with Transfer only"));
    assert!(body.contains("₦101.54"));
    assert!(body.contains("name=\"accepted_terms\""));
    assert!(body.contains("Candidate roster"));
    assert!(body.contains("Tinubu Bola Ahmed"));
    assert!(body.contains("data-candidate-filter"));
    assert!(body.contains("data-countdown"));
    assert!(!body.contains("Voting opens only when"));
}

#[tokio::test]
async fn unknown_poll_and_bad_receipts_return_error_pages() {
    let env = setup().await;
    let (status, _, body) = read(get(&env, "/election/not-a-poll").await).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("That record is not here."));

    let (status, _, body) = read(get(&env, "/receipt/not-a-code").await).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("That code does not look right."));

    let (status, _, body) =
        read(get(&env, "/receipt/pr_00000000000000000000000000000000").await).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("We could not find this receipt."));

    let (status, _, body) = read(
        get(
            &env,
            "/receipt/pr_00000000000000000000000000000000/fragment",
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value["code"], "not_found");
}

#[tokio::test]
async fn find_redirects_normalised_references_and_explains_bad_input() {
    let env = setup().await;
    let response = get(&env, "/find?ref=PR_ABCDEF0123456789ABCDEF0123456789").await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        header_value(&headers, "location"),
        "/receipt/pr_abcdef0123456789abcdef0123456789"
    );

    let response = get(&env, "/find?ref=tp26-1a2b3c4d-5e6f7a8b").await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        header_value(&headers, "location"),
        "/receipt/TP26-1A2B3C4D-5E6F7A8B"
    );

    let (status, _, body) = read(get(&env, "/find?ref=nonsense").await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Enter a receipt ID starting pr_"));
    assert!(body.contains("value=\"nonsense\""));
}

#[tokio::test]
async fn fragments_refresh_grid_and_tally() {
    let env = setup().await;
    let response = get(&env, "/partials/grid/home").await;
    let (status, headers, body) = read(response).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        header_value(&headers, "x-robots-tag"),
        "noindex, nofollow, noarchive"
    );
    assert!(body.contains("grid-live"));
    assert!(body.contains("data-tally-poll"));
    assert!(body.contains("President of Nigeria"));
    assert!(
        !body.contains("<html"),
        "fragment must not include the page shell"
    );

    let (status, _, body) = read(get(&env, "/partials/grid/state?q=lagos").await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Lagos"));
    assert!(!body.contains("Kano"));

    let (status, _, body) = read(get(&env, "/partials/tally/president-2027").await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("tally-board"));
    assert!(body.contains("No ballots counted yet"));

    let (status, _, body) = read(get(&env, "/partials/tally/missing").await).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("Poll not found"));
}

#[tokio::test]
async fn json_api_contracts() {
    let env = setup().await;

    let (status, headers, body) = read(get(&env, "/api/health").await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(header_value(&headers, "content-type").starts_with("application/json"));
    let value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(value["degraded"], false);
    assert_eq!(value["service"], "the-polls");

    let (status, _, body) = read(get(&env, "/api/health/ready").await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["ready"], true);

    let (status, _, body) = read(get(&env, "/api/config").await).await;
    assert_eq!(status, StatusCode::OK);
    let value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value["terms_version"], TERMS);
    assert_eq!(value["base_amount_kobo"], 10_000);
    assert_eq!(value["base_amount_ngn"], 100);
    assert_eq!(value["demo_mode"], true);
    assert_eq!(value["payments_ready"], true);
    assert_eq!(value["mode"], "test");

    let (status, _, body) = read(get(&env, "/api/terms").await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["version"],
        TERMS
    );

    let (status, _, body) = read(get(&env, "/api/elections").await).await;
    assert_eq!(status, StatusCode::OK);
    let elections: Vec<Value> = serde_json::from_str(&body).unwrap();
    let president = elections
        .iter()
        .find(|item| item["slug"] == "president-2027")
        .expect("presidential poll listed");
    assert_eq!(president["is_open"], true);
    assert_eq!(president["state"], "open");
    assert!(president["candidates"].as_array().unwrap().len() > 5);

    let (status, _, body) = read(get(&env, "/api/elections/president-2027").await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["slug"],
        "president-2027"
    );

    let (status, _, body) = read(get(&env, "/api/elections/nope").await).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value["code"], "not_found");
    assert_eq!(value["error"], "Poll not found");

    let (status, _, body) = read(get(&env, "/api/elections/president-2027/tally").await).await;
    assert_eq!(status, StatusCode::OK);
    let tally: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(tally["total_counted"], 0);

    let (status, _, body) = read(get(&env, "/api/tallies").await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(serde_json::from_str::<Value>(&body).unwrap()["tallies"].is_object());

    let (status, _, body) = read(get(&env, "/api/receipt/bad").await).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["code"],
        "invalid_receipt"
    );

    let (status, _, body) =
        read(get(&env, "/api/receipt/pr_00000000000000000000000000000000").await).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["code"],
        "not_found"
    );
}

#[tokio::test]
async fn vote_init_json_validates_and_returns_checkout_contract() {
    let env = setup().await;

    let response = post_json(
        &env,
        "/api/vote/init",
        json!({
            "election": "president-2027",
            "candidate_party": "NOPE",
            "accepted_terms": true,
            "terms_version": TERMS,
            "channel": "card",
        }),
    )
    .await;
    let (status, _, body) = read(response).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value["code"], "invalid_request");
    assert!(
        value["error"]
            .as_str()
            .unwrap()
            .contains("Choose a listed candidate")
    );

    // Even a stale `channel: "card"` client is forced onto Pay with Transfer;
    // no hosted-checkout URL is issued.
    let forced = create_checkout(&env, "card").await;
    assert!(forced["receipt_id"].as_str().unwrap().starts_with("pr_"));
    assert_eq!(forced["channel"], "transfer");
    assert_eq!(forced["base_amount_kobo"], 10_000);
    assert_eq!(forced["requested_amount_kobo"], 10_154);
    assert_eq!(forced["estimated_fee_kobo"], 154);
    assert!(forced["checkout_url"].is_null());
    assert_eq!(forced["transfer"]["amount_kobo"], 10_154);
    assert_eq!(forced["transfer"]["account_number"], "0123456789");
    assert!(env.mock.lock().unwrap().initialize_payloads.is_empty());

    let transfer = create_checkout(&env, "transfer").await;
    assert_eq!(transfer["channel"], "transfer");
    assert_eq!(transfer["base_amount_kobo"], 10_000);
    assert_eq!(transfer["requested_amount_kobo"], 10_154);
    assert_eq!(transfer["estimated_fee_kobo"], 154);
    assert!(transfer["checkout_url"].is_null());
    assert_eq!(transfer["transfer"]["amount_kobo"], 10_154);
    assert_eq!(transfer["transfer"]["account_number"], "0123456789");
    assert_eq!(transfer["transfer"]["bank"], "Test Bank");
    assert!(transfer["transfer"]["expires_at"].as_i64().unwrap() > polls_core::time::now_unix());
}

#[tokio::test]
async fn receipt_pages_are_candidate_blind_and_refreshable() {
    let env = setup().await;
    let transfer = create_checkout(&env, "transfer").await;
    let receipt_id = transfer["receipt_id"].as_str().unwrap().to_owned();

    let (status, headers, body) = read(get(&env, &format!("/receipt/{receipt_id}")).await).await;
    assert_eq!(status, StatusCode::OK);
    assert_security_headers(&headers);
    assert_page_shell(&body);
    assert!(body.contains(&receipt_id));
    assert!(body.contains("Test Bank"));
    assert!(body.contains("0123456789"));
    assert!(
        body.contains("₦101.54"),
        "receipt must show the exact transfer amount"
    );
    assert!(body.contains("Amount to transfer"));
    assert!(body.contains("data-receipt-poll"));
    assert!(!body.to_lowercase().contains("tinubu"));
    assert!(
        !body.contains(">APC<"),
        "receipt must not reveal the candidate or party"
    );
    assert!(body.contains("noindex"));

    let (status, _, body) = read(get(&env, &format!("/receipt/{receipt_id}/fragment")).await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("data-receipt-poll"));
    assert!(body.contains("₦101.54"));
    assert!(!body.contains("APC"));
    assert!(!body.contains("poll_"));

    let (status, _, body) = read(get(&env, &format!("/api/receipt/{receipt_id}")).await).await;
    assert_eq!(status, StatusCode::OK);
    let value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value["receipt_id"], receipt_id);
    assert_eq!(value["status"], "payment_pending");
    assert!(value.get("candidate_party").is_none());
    assert!(value.get("candidate").is_none());
}

#[tokio::test]
async fn vote_form_forces_transfer_redirect_and_sets_device_cookie() {
    let env = setup().await;
    // A stale card submission must not reach Paystack hosted checkout.
    let body = format!(
        "election=president-2027&candidate_party=APC&country_code=NG&state_code=LA&accepted_terms=1&terms_version={TERMS}&channel=card"
    );
    let response = post_form(&env, "/vote", &body).await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let location = header_value(&headers, "location");
    assert!(location.starts_with("/receipt/pr_"), "got {location}");
    assert!(env.mock.lock().unwrap().initialize_payloads.is_empty());
    let cookies = headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(cookies.contains("polls_device="));
    assert!(cookies.contains("HttpOnly"));
    assert!(cookies.contains("SameSite=Lax"));
    assert!(cookies.contains("Secure"));

    let body = format!(
        "election=president-2027&candidate_party=LP&accepted_terms=1&terms_version={TERMS}&channel=transfer"
    );
    let response = post_form(&env, "/vote", &body).await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let location = header_value(&headers, "location");
    assert!(location.starts_with("/receipt/pr_"), "got {location}");
}

#[tokio::test]
async fn vote_form_errors_rerender_ballot_and_rate_limit_returns_429() {
    let env = setup().await;
    let body = format!(
        "election=president-2027&candidate_party=NOPE&accepted_terms=1&terms_version={TERMS}&channel=cash"
    );
    let response =
        post_form_with(&env, "/vote", &body, &[("x-forwarded-for", "203.0.113.9")]).await;
    let (status, headers, html) = read(response).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_security_headers(&headers);
    assert!(html.contains("Choose a listed candidate"));
    assert!(html.contains("name=\"candidate_party\""));

    // VoteInit allows 12 hits per window per client key; the error above was hit 1.
    for _ in 0..11 {
        let response =
            post_form_with(&env, "/vote", &body, &[("x-forwarded-for", "203.0.113.9")]).await;
        let (status, _, _) = read(response).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let response =
        post_form_with(&env, "/vote", &body, &[("x-forwarded-for", "203.0.113.9")]).await;
    let (status, headers, html) = read(response).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let retry: u64 = header_value(&headers, "retry-after").parse().unwrap();
    assert!((290..=300).contains(&retry), "retry-after was {retry}");
    assert!(html.contains("Too many requests"));
    assert_security_headers(&headers);
}

#[tokio::test]
async fn vote_json_rate_limits_per_client_key() {
    let env = setup().await;
    let payload = json!({
        "election": "president-2027",
        "candidate_party": "APC",
        "accepted_terms": true,
        "terms_version": TERMS,
        "channel": "card",
    });
    for _ in 0..12 {
        let response = post_json(&env, "/api/vote/init", payload.clone()).await;
        let (status, _, _) = read(response).await;
        assert_eq!(status, StatusCode::OK);
    }
    let response = post_json(&env, "/api/vote/init", payload).await;
    let (status, headers, body) = read(response).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let retry: u64 = header_value(&headers, "retry-after").parse().unwrap();
    assert!((290..=300).contains(&retry), "retry-after was {retry}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["code"],
        "rate_limited"
    );
}

#[tokio::test]
async fn assets_and_metadata_are_served_with_expected_headers() {
    let env = setup().await;

    let (status, headers, body) = read(get(&env, "/assets/app.css").await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(header_value(&headers, "content-type").starts_with("text/css"));
    assert_eq!(
        header_value(&headers, "cache-control"),
        "public, max-age=300"
    );
    assert_security_headers(&headers);
    assert!(body.contains(":root"));
    assert!(body.contains("/* ===== shared/styles/tokens.css ===== */"));

    let (status, headers, body) = read(get(&env, "/assets/app.js").await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(header_value(&headers, "content-type").starts_with("text/javascript"));
    assert_eq!(
        header_value(&headers, "cache-control"),
        "public, max-age=300"
    );
    assert!(body.contains("initCountdowns"));

    let (status, headers, _) = read(get(&env, "/favicon.svg").await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(header_value(&headers, "content-type"), "image/svg+xml");

    let (status, headers, body) = read(get(&env, "/og-image.png").await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(header_value(&headers, "content-type"), "image/png");
    assert!(body.len() > 1000);

    let (status, headers, body) = read(get(&env, "/robots.txt").await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(header_value(&headers, "content-type").starts_with("text/plain"));
    assert!(body.contains("Disallow: /admin"));
    assert!(body.contains("Disallow: /receipt"));
    assert!(body.contains("Disallow: /partials/"));
    assert!(body.contains("Sitemap: https://polls.example/sitemap.xml"));

    let (status, headers, body) = read(get(&env, "/sitemap.xml").await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(header_value(&headers, "content-type").starts_with("application/xml"));
    assert!(body.contains("<loc>https://polls.example/election/president-2027</loc>"));
    assert!(body.contains("<loc>https://polls.example/method</loc>"));
}

#[tokio::test]
async fn webhook_verifies_hmac_and_callback_redirects() {
    let env = setup().await;
    let body = r#"{"event":"charge.success","data":{"id":1,"reference":"poll_unknown"}}"#;

    let (status, _, response) =
        read(post_raw(&env, "/api/paystack/webhook", body, &[]).await).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        serde_json::from_str::<Value>(&response).unwrap()["code"],
        "invalid_signature"
    );

    let (status, _, _) = read(
        post_raw(
            &env,
            "/api/paystack/webhook",
            body,
            &[("x-paystack-signature", "deadbeef")],
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let signature = hmac512_hex("sk_test_webkey", body.as_bytes());
    let (status, _, response) = read(
        post_raw(
            &env,
            "/api/paystack/webhook",
            body,
            &[("x-paystack-signature", &signature)],
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_str::<Value>(&response).unwrap()["ok"],
        true
    );

    let (status, headers, _) = read(get(&env, "/api/paystack/callback").await).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(header_value(&headers, "location"), "/");

    let (status, headers, _) =
        read(get(&env, "/api/paystack/callback?reference=poll_missing").await).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(header_value(&headers, "location"), "/find");
}

#[tokio::test]
async fn admin_requires_login_and_marks_pages_noindex() {
    let env = setup().await;
    let response = get(&env, "/admin").await;
    let (status, headers, body) = read(response).await;
    assert_eq!(status, StatusCode::OK);
    assert_security_headers(&headers);
    assert_eq!(
        header_value(&headers, "x-robots-tag"),
        "noindex, nofollow, noarchive"
    );
    assert!(body.contains("Operations console"));
    assert!(body.contains("action=\"/admin/login\""));
    assert!(!body.contains("Signed in as"));
    assert!(body.contains("noindex"));

    // Mutating routes without a session bounce back to the login page.
    for (uri, body) in [
        (
            "/admin/settings",
            "key=paid_polling_enabled&enabled=false&_csrf=x",
        ),
        ("/admin/elections/president-2027/close", "_csrf=x"),
        ("/admin/logout", "_csrf=x"),
    ] {
        let response = post_form(&env, uri, body).await;
        let (status, headers, _) = read(response).await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{uri}");
        assert_eq!(header_value(&headers, "location"), "/admin", "{uri}");
    }
}

#[tokio::test]
async fn admin_login_rejects_bad_credentials_and_rate_limits() {
    let env = setup().await;
    let response = post_form(
        &env,
        "/admin/login",
        "username=admin&password=wrong-password",
    )
    .await;
    let (status, headers, body) = read(response).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_security_headers(&headers);
    assert!(body.contains("Invalid credentials."));
    assert!(!headers.contains_key(header::SET_COOKIE));

    for _ in 0..5 {
        let response = post_form_with(
            &env,
            "/admin/login",
            "username=admin&password=wrong-password",
            &[("x-forwarded-for", "198.51.100.7")],
        )
        .await;
        let (status, _, _) = read(response).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let response = post_form_with(
        &env,
        "/admin/login",
        &format!("username={ADMIN_USER}&password={ADMIN_PASSWORD}"),
        &[("x-forwarded-for", "198.51.100.7")],
    )
    .await;
    let (status, headers, body) = read(response).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let retry: u64 = header_value(&headers, "retry-after").parse().unwrap();
    // Password hashing consumes part of the window on slow CI runners.
    assert!((560..=600).contains(&retry), "retry-after was {retry}");
    assert!(body.contains("Too many requests"));
}

#[tokio::test]
async fn admin_session_cookie_csrf_and_logout() {
    let env = setup().await;
    let response = post_form(
        &env,
        "/admin/login",
        &format!("username={ADMIN_USER}&password={ADMIN_PASSWORD}"),
    )
    .await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        header_value(&headers, "location"),
        "/admin?notice=signed_in"
    );
    let set_cookie = header_value(&headers, "set-cookie");
    assert!(set_cookie.contains("Path=/admin"));
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Strict"));
    assert!(set_cookie.contains("Secure"));
    let cookie = extract_admin_cookie(&headers);

    let response = get_with(&env, "/admin?notice=signed_in", &[("cookie", &cookie)]).await;
    let (status, headers, body) = read(response).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        header_value(&headers, "x-robots-tag"),
        "noindex, nofollow, noarchive"
    );
    assert!(body.contains("Signed in as"));
    assert!(body.contains(ADMIN_USER));
    assert!(body.contains("Signed in to the restricted admin console."));
    assert!(body.contains("Switches and sign-offs"));
    assert!(body.contains("Polls and rosters"));
    assert!(body.contains("Refunds"));
    assert!(body.contains("Reference lookup"));
    assert!(body.contains("Who can sign in"));
    assert!(body.contains("Operator actions"));
    assert!(body.contains("data-confirm"));
    let csrf = extract_csrf(&body);
    assert!(!csrf.is_empty());

    // Wrong CSRF is rejected before touching state.
    let response = post_form_with(
        &env,
        "/admin/settings",
        "key=paid_polling_enabled&enabled=false&_csrf=wrong",
        &[("cookie", &cookie)],
    )
    .await;
    let (status, headers, body) = read(response).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_security_headers(&headers);
    assert!(body.contains("Request could not be verified"));
    let enabled: String =
        sqlx::query_scalar("SELECT value FROM admin_settings WHERE key='paid_polling_enabled'")
            .fetch_optional(&env.db)
            .await
            .unwrap()
            .unwrap_or_default();
    assert!(
        enabled.is_empty(),
        "rejected request must not write a setting"
    );

    // Logout deletes the session and clears the cookie.
    let response = post_form_with(
        &env,
        "/admin/logout",
        &format!("_csrf={csrf}"),
        &[("cookie", &cookie)],
    )
    .await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        header_value(&headers, "location"),
        "/admin?notice=signed_out"
    );
    assert!(header_value(&headers, "set-cookie").contains("Max-Age=0"));

    let (status, _, body) = read(get_with(&env, "/admin", &[("cookie", &cookie)]).await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Your session expired or was ended. Sign in again."));
    assert!(!body.contains("Signed in as"));
}

#[tokio::test]
async fn admin_can_toggle_settings_update_roster_close_reopen_and_create_account() {
    let env = setup().await;
    let (cookie, csrf) = login(&env).await;
    let auth = [("cookie", cookie.as_str())];

    let response = post_form_with(
        &env,
        "/admin/settings",
        &format!("_csrf={csrf}&key=paid_polling_enabled&enabled=false"),
        &auth,
    )
    .await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        header_value(&headers, "location"),
        "/admin?notice=setting_saved#settings"
    );
    let (value, updated_by): (String, i64) = sqlx::query_as(
        "SELECT value, updated_by FROM admin_settings WHERE key='paid_polling_enabled'",
    )
    .fetch_one(&env.db)
    .await
    .unwrap();
    assert_eq!(value, "false");
    assert!(updated_by > 0);

    // Unknown setting keys are rejected with a rendered error, not a redirect.
    let response = post_form_with(
        &env,
        "/admin/settings",
        &format!("_csrf={csrf}&key=not_a_real_setting&enabled=true"),
        &auth,
    )
    .await;
    let (status, _, body) = read(response).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("Unknown setting"));

    let response = post_form_with(
        &env,
        "/admin/elections/president-2027/roster",
        &format!("_csrf={csrf}&status=ready"),
        &auth,
    )
    .await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        header_value(&headers, "location"),
        "/admin?notice=roster_saved#elections"
    );
    let roster: String =
        sqlx::query_scalar("SELECT roster_status FROM elections WHERE slug='president-2027'")
            .fetch_one(&env.db)
            .await
            .unwrap();
    assert_eq!(roster, "ready");

    let response = post_form_with(
        &env,
        "/admin/elections/president-2027/close",
        &format!("_csrf={csrf}"),
        &auth,
    )
    .await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        header_value(&headers, "location"),
        "/admin?notice=closed#elections"
    );
    let closed_at: Option<i64> =
        sqlx::query_scalar("SELECT force_closed_at FROM elections WHERE slug='president-2027'")
            .fetch_one(&env.db)
            .await
            .unwrap();
    assert!(closed_at.is_some());

    let response = post_form_with(
        &env,
        "/admin/elections/president-2027/reopen",
        &format!("_csrf={csrf}"),
        &auth,
    )
    .await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        header_value(&headers, "location"),
        "/admin?notice=reopened#elections"
    );
    let closed_at: Option<i64> =
        sqlx::query_scalar("SELECT force_closed_at FROM elections WHERE slug='president-2027'")
            .fetch_one(&env.db)
            .await
            .unwrap();
    assert!(closed_at.is_none());

    // Account creation validates the confirmation and password length.
    let response = post_form_with(
        &env,
        "/admin/accounts",
        &format!("_csrf={csrf}&username=ops&password=another-very-strong-password&password_confirm=different-very-strong-password"),
        &auth,
    )
    .await;
    let (status, _, body) = read(response).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("Passwords do not match."));

    let response = post_form_with(
        &env,
        "/admin/accounts",
        &format!("_csrf={csrf}&username=ops&password=short&password_confirm=short"),
        &auth,
    )
    .await;
    let (status, _, body) = read(response).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("at least 16 characters"));

    let response = post_form_with(
        &env,
        "/admin/accounts",
        &format!("_csrf={csrf}&username=ops&password=another-very-strong-password&password_confirm=another-very-strong-password"),
        &auth,
    )
    .await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        header_value(&headers, "location"),
        "/admin?notice=account_created#accounts"
    );

    let ops_id: i64 = sqlx::query_scalar("SELECT id FROM admins WHERE username='ops'")
        .fetch_one(&env.db)
        .await
        .unwrap();
    let response = post_form_with(
        &env,
        &format!("/admin/accounts/{ops_id}/active"),
        &format!("_csrf={csrf}&active=false"),
        &auth,
    )
    .await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        header_value(&headers, "location"),
        "/admin?notice=account_updated#accounts"
    );
    let active: i64 = sqlx::query_scalar("SELECT active FROM admins WHERE id=?")
        .bind(ops_id)
        .fetch_one(&env.db)
        .await
        .unwrap();
    assert_eq!(active, 0);

    // Every mutating action is in the audit trail, and the dashboard renders it.
    let actions: Vec<String> = sqlx::query_scalar("SELECT action FROM admin_audit ORDER BY id")
        .fetch_all(&env.db)
        .await
        .unwrap();
    assert!(actions.len() >= 6, "audit actions: {actions:?}");
    let (_, _, body) = read(get_with(&env, "/admin?page=1", &auth).await).await;
    assert!(body.contains("force_close"));
    assert!(body.contains("reopen_election"));
    assert!(body.contains("ops"));
}

#[tokio::test]
async fn admin_lookup_finds_reference_and_audits_it() {
    let env = setup().await;
    let (cookie, csrf) = login(&env).await;
    let auth = [("cookie", cookie.as_str())];

    let checkout = create_checkout(&env, "card").await;
    let receipt_id = checkout["receipt_id"].as_str().unwrap();
    let reference: String = sqlx::query_scalar(
        "SELECT p.reference FROM payments p JOIN ballots b ON b.id=p.ballot_id WHERE b.receipt_id=?",
    )
    .bind(receipt_id)
    .fetch_one(&env.db)
    .await
    .unwrap();

    let response = post_form_with(
        &env,
        "/admin/lookup",
        &format!("_csrf={csrf}&reference={reference}"),
        &auth,
    )
    .await;
    let (status, _, body) = read(response).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(receipt_id));
    assert!(body.contains("President of Nigeria"));
    assert!(body.contains("Payment lookup") || body.contains("Reference lookup"));

    let lookups: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM admin_audit WHERE action='payment_lookup'")
            .fetch_one(&env.db)
            .await
            .unwrap();
    assert_eq!(lookups, 1);

    let response = post_form_with(
        &env,
        "/admin/lookup",
        &format!("_csrf={csrf}&reference=poll_missing"),
        &auth,
    )
    .await;
    let (status, _, body) = read(response).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("Payment reference not found."));
}

#[tokio::test]
async fn admin_refund_actions_handle_missing_receipt_and_queue_rendering() {
    let env = setup().await;
    let (cookie, csrf) = login(&env).await;
    let auth = [("cookie", cookie.as_str())];

    // An unknown receipt is a client-visible error rendered in the console.
    let response = post_form_with(
        &env,
        "/admin/refunds/retry",
        &format!("_csrf={csrf}&receipt_id=pr_00000000000000000000000000000000"),
        &auth,
    )
    .await;
    let (status, _, body) = read(response).await;
    assert!(
        matches!(status, StatusCode::NOT_FOUND | StatusCode::CONFLICT),
        "got {status}"
    );
    assert!(body.contains("Operations console"));

    let response = post_form_with(
        &env,
        "/admin/refunds/check",
        &format!("_csrf={csrf}&receipt_id=pr_00000000000000000000000000000000"),
        &auth,
    )
    .await;
    let (status, _, _) = read(response).await;
    assert!(
        matches!(status, StatusCode::NOT_FOUND | StatusCode::CONFLICT),
        "got {status}"
    );
}

#[tokio::test]
async fn disabling_an_admin_ends_their_live_session() {
    let env = setup().await;
    let (cookie, csrf) = login(&env).await;
    let auth = [("cookie", cookie.as_str())];

    let response = post_form_with(
        &env,
        "/admin/accounts",
        &format!("_csrf={csrf}&username=ops&password=another-very-strong-password&password_confirm=another-very-strong-password"),
        &auth,
    )
    .await;
    assert_eq!(read(response).await.0, StatusCode::SEE_OTHER);

    let ops_login = post_form(
        &env,
        "/admin/login",
        "username=ops&password=another-very-strong-password",
    )
    .await;
    let (status, headers, _) = read(ops_login).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let ops_cookie = extract_admin_cookie(&headers);
    let ops_csrf = extract_csrf(
        &read(get_with(&env, "/admin", &[("cookie", &ops_cookie)]).await)
            .await
            .2,
    );

    // ops disables the bootstrap admin; the bootstrap session dies immediately.
    let bootstrap_id: i64 = sqlx::query_scalar("SELECT id FROM admins WHERE username='admin'")
        .fetch_one(&env.db)
        .await
        .unwrap();
    let response = post_form_with(
        &env,
        &format!("/admin/accounts/{bootstrap_id}/active"),
        &format!("_csrf={ops_csrf}&active=false"),
        &[("cookie", &ops_cookie)],
    )
    .await;
    assert_eq!(read(response).await.0, StatusCode::SEE_OTHER);

    let (status, _, body) = read(get_with(&env, "/admin", &auth).await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Your session expired or was ended. Sign in again."));
    assert!(!body.contains("Signed in as"));

    // ops cannot disable their own account.
    let ops_id: i64 = sqlx::query_scalar("SELECT id FROM admins WHERE username='ops'")
        .fetch_one(&env.db)
        .await
        .unwrap();
    let response = post_form_with(
        &env,
        &format!("/admin/accounts/{ops_id}/active"),
        &format!("_csrf={ops_csrf}&active=false"),
        &[("cookie", &ops_cookie)],
    )
    .await;
    let (status, _, body) = read(response).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body.contains("cannot disable your own account"));
}

#[tokio::test]
async fn admin_store_fault_renders_a_clear_500_page() {
    let env = setup().await;
    let (cookie, _) = login(&env).await;
    env.db.close().await;

    let response = get_with(&env, "/admin", &[("cookie", &cookie)]).await;
    let (status, headers, body) = read(response).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_security_headers(&headers);
    assert_page_shell(&body);
    assert!(body.contains("That page could not be loaded."));
    assert!(body.contains("store fault"));
}

#[tokio::test]
async fn public_store_fault_renders_a_clear_500_page() {
    let env = setup().await;
    env.db.close().await;
    let response = get(&env, "/").await;
    let (status, headers, body) = read(response).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_security_headers(&headers);
    assert!(body.contains("That page could not be loaded."));

    let response = get(&env, "/api/health").await;
    let (status, _, body) = read(response).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value["ok"], false);
}

#[tokio::test]
async fn admin_can_change_own_password_and_other_sessions_are_signed_out() {
    let env = setup().await;
    let (cookie, csrf) = login(&env).await;
    let auth = [("cookie", cookie.as_str())];

    // A second live session for the same admin, created before the change.
    let second_login = post_form(
        &env,
        "/admin/login",
        &format!("username={ADMIN_USER}&password={ADMIN_PASSWORD}"),
    )
    .await;
    let (status, headers, _) = read(second_login).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let other_cookie = extract_admin_cookie(&headers);

    // Wrong current password, mismatched confirmation and short password all
    // re-render the console with a clear error and change nothing.
    let response = post_form_with(
        &env,
        "/admin/password",
        &format!("_csrf={csrf}&current_password=wrong-password&new_password=my-new-strong-password&new_password_confirm=my-new-strong-password"),
        &auth,
    )
    .await;
    let (status, _, body) = read(response).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("Current password is incorrect."));

    let response = post_form_with(
        &env,
        "/admin/password",
        &format!("_csrf={csrf}&current_password={ADMIN_PASSWORD}&new_password=my-new-strong-password&new_password_confirm=different-strong-password"),
        &auth,
    )
    .await;
    let (status, _, body) = read(response).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("New passwords do not match."));

    let response = post_form_with(
        &env,
        "/admin/password",
        &format!("_csrf={csrf}&current_password={ADMIN_PASSWORD}&new_password=short&new_password_confirm=short"),
        &auth,
    )
    .await;
    let (status, _, body) = read(response).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("at least 16 characters"));

    let new_password = "my-new-strong-password";
    let response = post_form_with(
        &env,
        "/admin/password",
        &format!("_csrf={csrf}&current_password={ADMIN_PASSWORD}&new_password={new_password}&new_password_confirm={new_password}"),
        &auth,
    )
    .await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        header_value(&headers, "location"),
        "/admin?notice=password_changed#accounts"
    );

    // The current session survives; the other session is signed out.
    let (status, _, body) =
        read(get_with(&env, "/admin?notice=password_changed", &auth).await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Password changed. Other sessions for your account were signed out."));
    assert!(body.contains("Signed in as"));

    let (_, _, body) = read(get_with(&env, "/admin", &[("cookie", &other_cookie)]).await).await;
    assert!(body.contains("Your session expired or was ended. Sign in again."));

    // Old password no longer works; the new one does.
    let response = post_form(
        &env,
        "/admin/login",
        &format!("username={ADMIN_USER}&password={ADMIN_PASSWORD}"),
    )
    .await;
    assert_eq!(read(response).await.0, StatusCode::UNAUTHORIZED);
    let response = post_form(
        &env,
        "/admin/login",
        &format!("username={ADMIN_USER}&password={new_password}"),
    )
    .await;
    assert_eq!(read(response).await.0, StatusCode::SEE_OTHER);

    let actions: Vec<String> = sqlx::query_scalar("SELECT action FROM admin_audit ORDER BY id")
        .fetch_all(&env.db)
        .await
        .unwrap();
    assert!(actions.contains(&"password_changed".to_owned()));
    let (_, _, body) = read(get_with(&env, "/admin", &auth).await).await;
    assert!(body.contains("Change your password"));
    assert!(body.contains("action=\"/admin/password\""));
}

#[tokio::test]
async fn checkout_email_uses_a_paystack_accepted_domain() {
    // The deployment used to carry receipts.invalid, which Paystack rejects
    // with `"email" must be a valid email`. A reserved value is now ignored and
    // the public host is used instead.
    let env = setup_with(&[("PAYSTACK_SYNTHETIC_EMAIL_DOMAIN", "receipts.invalid")]).await;
    create_checkout(&env, "card").await;
    let payloads = env.mock.lock().unwrap().charge_payloads.clone();
    let email = payloads.last().unwrap()["email"]
        .as_str()
        .unwrap()
        .to_owned();
    let domain = email.split_once('@').unwrap().1.to_owned();
    assert_eq!(domain, "thepolls.site");
    assert!(!domain.ends_with(".invalid"));
    // Paystack's initialize endpoint only allows - . = and alphanumerics.
    let reference = payloads.last().unwrap()["reference"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(reference.starts_with("poll-"), "reference was {reference}");
    assert!(!reference.contains('_'), "underscore breaks card checkout");

    let env = setup_with(&[
        ("PUBLIC_BASE_URL", "https://thepolls.site"),
        ("PAYSTACK_SYNTHETIC_EMAIL_DOMAIN", "mail.thepolls.site"),
    ])
    .await;
    create_checkout(&env, "card").await;
    let payloads = env.mock.lock().unwrap().charge_payloads.clone();
    let email = payloads.last().unwrap()["email"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(email.ends_with("@mail.thepolls.site"), "email was {email}");
}

#[tokio::test]
async fn admin_can_save_paystack_keys_encrypted_and_checkout_uses_them() {
    let env = setup().await;
    let (cookie, csrf) = login(&env).await;
    let response = post_form_with(
        &env,
        "/admin/secrets/paystack",
        &format!(
            "_csrf={csrf}&secret_key=sk_test_console_key_1234567890&public_key=pk_test_console_key_1234"
        ),
        &[("cookie", &cookie)],
    )
    .await;
    let (status, headers, body) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "body: {body}");
    assert!(header_value(&headers, "location").contains("notice=keys_saved"));

    let response = get_with(&env, "/admin", &[("cookie", &cookie)]).await;
    let (_, _, body) = read(response).await;
    assert!(body.contains("test · ••••7890"));
    assert!(body.contains("Saved in console"));
    assert!(
        !body.contains("sk_test_console_key_1234567890"),
        "the secret key must never be rendered back"
    );

    create_checkout(&env, "card").await;
    let auth = env.mock.lock().unwrap().charge_auth.clone();
    assert_eq!(
        auth.last().map(String::as_str),
        Some("Bearer sk_test_console_key_1234567890"),
        "checkout must use the console key"
    );

    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key,ciphertext FROM admin_secrets")
        .fetch_all(&env.db)
        .await
        .unwrap();
    assert!(!rows.is_empty());
    assert!(
        rows.iter()
            .all(|(_, ciphertext)| !ciphertext.contains("sk_test_console")),
        "stored secrets must be encrypted"
    );

    let response = post_form_with(
        &env,
        "/admin/secrets/paystack",
        &format!("_csrf={csrf}&secret_key=bad_live_key_1234567890abcdef&public_key="),
        &[("cookie", &cookie)],
    )
    .await;
    let (status, _, body) = read(response).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("Paystack secret keys start with"));

    let response = post_form_with(
        &env,
        "/admin/secrets/paystack/clear",
        &format!("_csrf={csrf}&target=paystack"),
        &[("cookie", &cookie)],
    )
    .await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(header_value(&headers, "location").contains("notice=keys_removed"));
}

#[tokio::test]
async fn google_signin_creates_allowlisted_admin_and_rejects_others() {
    let probe = setup().await;
    let base = probe.base.clone();
    let userinfo = format!("{base}/userinfo");
    let env = setup_with(&[
        ("GOOGLE_CLIENT_ID", "test-client.apps.googleusercontent.com"),
        ("GOOGLE_CLIENT_SECRET", "test-client-secret"),
        ("GOOGLE_ALLOWED_EMAILS", "owner@example.com"),
        ("GOOGLE_OAUTH_BASE", &base),
        ("GOOGLE_USERINFO_URL", &userinfo),
    ])
    .await;

    let (_, _, login_page) = read(get(&env, "/admin").await).await;
    assert!(login_page.contains("Continue with Google"));
    assert!(login_page.contains("/admin/auth/google"));

    fn state_from(headers: &HeaderMap, status: StatusCode, body: &str) -> String {
        let location = header_value(headers, "location");
        assert_eq!(status, StatusCode::SEE_OTHER, "status={status} body={body}");
        assert!(
            location.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"),
            "unexpected location: {location}"
        );
        assert!(location.contains("client_id=test-client.apps.googleusercontent.com"));
        assert!(location.contains(
            "redirect_uri=https%3A%2F%2Fpolls.example%2Fadmin%2Fauth%2Fgoogle%2Fcallback"
        ));
        let rest = location.split("state=").nth(1).unwrap();
        rest.split('&').next().unwrap().to_owned()
    }

    // Allowlisted email: creates the admin account and signs in.
    let (status, headers, body) = read(get(&env, "/admin/auth/google").await).await;
    let state = state_from(&headers, status, &body);
    let (status, headers, _) = read(
        get(
            &env,
            &format!("/admin/auth/google/callback?code=owner&state={state}"),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(header_value(&headers, "location").contains("notice=signed_in"));
    let cookie = extract_admin_cookie(&headers);
    let (status, _, body) = read(get_with(&env, "/admin", &[("cookie", &cookie)]).await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("owner@example.com"));
    let admins: Vec<(String, i64)> =
        sqlx::query_as("SELECT username,active FROM admins WHERE username='owner@example.com'")
            .fetch_all(&env.db)
            .await
            .unwrap();
    assert_eq!(admins.len(), 1);

    // The state token is one-time.
    let (status, _, body) = read(
        get(
            &env,
            &format!("/admin/auth/google/callback?code=owner&state={state}"),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body.contains("expired or was already used"));

    // Email outside the allowlist is refused.
    let (status, headers, body) = read(get(&env, "/admin/auth/google").await).await;
    let state = state_from(&headers, status, &body);
    let (status, _, body) = read(
        get(
            &env,
            &format!("/admin/auth/google/callback?code=stranger&state={state}"),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body.contains("allowlist"));

    // Unverified Google email is refused.
    let (status, headers, body) = read(get(&env, "/admin/auth/google").await).await;
    let state = state_from(&headers, status, &body);
    let (status, _, body) = read(
        get(
            &env,
            &format!("/admin/auth/google/callback?code=unverified&state={state}"),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body.contains("not verified"));

    // Password sign-in still works alongside Google.
    let response = post_form(
        &env,
        "/admin/login",
        &format!("username={ADMIN_USER}&password={ADMIN_PASSWORD}"),
    )
    .await;
    let (status, _, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn tallies_carry_not_inec_watermark_and_export_button() {
    let env = setup().await;
    let (status, _, body) = read(get(&env, "/election/president-2027").await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("class=\"not-inec-watermark\""));
    assert!(body.contains(">NOT INEC</span>"));
    assert!(body.contains("data-export-button"));
    assert!(body.contains("Export result image"));
    assert!(body.contains("data-export-tally"));
    assert!(body.contains("data-export-title=\"President of Nigeria\""));
    assert!(body.contains("data-export-url=\"https://polls.example/election/president-2027\""));

    // Compact result cards on the home page carry the watermark too.
    let (_, _, home) = read(get(&env, "/").await).await;
    assert!(home.contains("not-inec-watermark"));
    assert!(
        !home.contains("data-export-button"),
        "compact cards have no export button"
    );
}

#[tokio::test]
async fn federal_and_state_pages_list_senate_house_and_assembly_races() {
    let env = setup().await;
    let (status, _, federal) = read(get(&env, "/federal").await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(federal.contains("Abia Central Senatorial District"));
    assert!(federal.contains("Lagos Mainland Federal Constituency"));
    assert!(federal.contains("data-race-filter=\"senate\""));
    assert!(federal.contains("data-race-filter=\"house\""));
    assert!(federal.contains("/election/senate-abia-abia-central-2027"));
    assert!(
        !federal.contains("Roster not published"),
        "federal placeholders should be replaced by real rosters"
    );

    let (status, _, state) = read(get(&env, "/state?q=Abia").await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(state.contains("Aba North State Constituency"));
    assert!(state.contains("data-race-filter=\"assembly\""));
    assert!(state.contains("/election/assembly-abia-aba-north-2027"));
    // The query filters assembly races to Abia.
    assert!(!state.contains("Ikeja I State Constituency"));

    // The assembly race page renders its candidates and is vote-locked while
    // the roster is pending QA.
    let (status, _, race) = read(get(&env, "/election/assembly-abia-aba-north-2027").await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(race.contains("Ukata Kalu"));
    assert!(race.contains("ROSTER QA PENDING") || race.contains("Roster QA pending"));

    // A new senate race is classified correctly and does not leak into the
    // governorship state finder.
    let (_, _, home) = read(get(&env, "/").await).await;
    assert!(home.contains("109 races"));
    assert!(home.contains("350 races"));
    assert!(home.contains("991 races"));
}

#[tokio::test]
async fn admin_can_filter_paginate_and_bulk_verify_rosters() {
    let env = setup().await;
    let (cookie, csrf) = login(&env).await;
    let (status, _, body) =
        read(get_with(&env, "/admin?etype=senate", &[("cookie", &cookie)]).await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Showing 1–30 of 109 races"));
    assert!(body.contains("Verify all pending Senate rosters"));
    assert!(body.contains("Abia Central Senatorial District"));

    let (status, _, page2) =
        read(get_with(&env, "/admin?etype=senate&epage=4", &[("cookie", &cookie)]).await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page2.contains("Showing 91–109 of 109 races"));

    let response = post_form_with(
        &env,
        "/admin/rosters/verify",
        &format!("_csrf={csrf}&kind=senate"),
        &[("cookie", &cookie)],
    )
    .await;
    let (status, headers, _) = read(response).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(header_value(&headers, "location").contains("notice=rosters_verified"));

    let senate_ready: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM elections WHERE slug LIKE 'senate-%' AND roster_status='ready'",
    )
    .fetch_one(&env.db)
    .await
    .unwrap();
    assert_eq!(senate_ready, 109);
    let governor_pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM elections WHERE slug LIKE '%-governor-%' AND roster_status='pending_qa'",
    )
    .fetch_one(&env.db)
    .await
    .unwrap();
    assert_eq!(
        governor_pending, 28,
        "other race families must stay untouched"
    );
    let audit: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM admin_audit WHERE action='roster_bulk_changed' AND target='senate-%'",
    )
    .fetch_one(&env.db)
    .await
    .unwrap();
    assert_eq!(audit, 1);
}
