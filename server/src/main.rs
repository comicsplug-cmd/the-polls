//! The Polls API.
//!
//! This file is the crate root only: module wiring, the router, process
//! startup. Everything else lives in the module that owns it. Leaf modules
//! import their siblings explicitly; only this root globs, because assembling
//! the router is the one place that names everything.
//!
//!   config    environment parsing and the launch gates
//!   state     the shared `AppState` and the in-process rate limiter
//!   metrics   the payment-path counters behind `/api/metrics`
//!   models    request/response DTOs and the row types `sqlx` decodes into
//!   db        pool construction, seeding, and the admin audit trail
//!   util      small pure helpers: money, dates, HMAC, vote codes
//!   routes    HTTP surface, split public vs. vote
//!   payments  Paystack init/verify/webhook/settlement and refunds
//!   admin     the operator console endpoints
//!   workers   the retention and reconciliation background loops
//!   tests     the integration suite, kept out of this file

mod admin;
mod config;
mod db;
mod error;
mod metrics;
mod models;
mod payments;
mod prelude;
mod routes;
mod state;
mod util;
mod workers;

#[cfg(test)]
mod tests;

use prelude::*;

use admin::*;
use config::Config;
use db::*;
use metrics::*;
use routes::public::*;
use routes::vote::*;
use state::*;
use util::*;
use workers::*;

use tower_http::trace::{DefaultOnFailure, DefaultOnResponse, TraceLayer};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A `.env` file is a development convenience, not a production input. In a
    // container the real environment is authoritative, and a stray file in the
    // working directory would silently override it — including the Paystack
    // secret that also verifies webhook signatures.
    if cfg!(debug_assertions) {
        dotenvy::dotenv().ok();
    }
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
        metrics: Arc::new(Metrics::default()),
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
        .route("/api/metrics", get(metrics))
        .route("/api/config", get(public_config))
        .route("/api/terms", get(terms))
        .route("/api/elections", get(list_elections))
        .route("/api/elections/{slug}", get(get_election))
        .route("/api/elections/{slug}/tally", get(get_tally))
        // Every poll's tally in one response. The home page used to call
        // `/tally` once per poll: 29 round trips per render, and 29 client
        // timers per open tab.
        .route("/api/tallies", get(list_tallies))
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
        .route("/api/admin/reopen-election", post(admin_reopen_election))
        .route("/api/admin/settings", get(admin_settings_list).post(admin_setting_set))
        .route("/api/admin/accounts", get(admin_accounts_list).post(admin_create_account))
        .route("/api/admin/accounts/{id}/active", post(admin_set_account_active))
        .layer(RequestBodyLimitLayer::new(64 * 1024))
        .layer(cors)
        // Outermost, so a request rejected by the body limit or by CORS is still
        // recorded. The span carries method and path only — never the query
        // string, which is where Paystack's private reference travels.
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(RequestSpan)
                // A 5xx is logged at WARN, not ERROR. "Checkout is not enabled"
                // is a deliberate 503 in preview mode; if that shared a level
                // with reconciliation failures, an ERROR alert would page on
                // every visitor to a preview deployment.
                .on_response(DefaultOnResponse::new().level(tracing::Level::INFO))
                .on_failure(DefaultOnFailure::new().level(tracing::Level::WARN)),
        )
        .with_state(state.clone());

    tokio::spawn(retention_worker(state.clone()));
    let address: SocketAddr = config.bind.parse()?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    info!("The Polls API listening on {}", address);
    // `ConnectInfo` is how the rate limiter learns the socket peer, so a request
    // arriving without a trustworthy `X-Forwarded-For` is still bucketed per
    // connection instead of collapsing into one shared bucket.
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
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
