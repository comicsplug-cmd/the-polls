//! The Polls web application: Axum server, server-rendered Maud components,
//! assets and route handlers. No `unsafe` code.
#![forbid(unsafe_code)]

pub mod components;
pub mod http;
pub mod routes;
pub mod shared;
pub mod state;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{get, post};
use tower_http::trace::TraceLayer;

use crate::state::WebState;

pub fn build_router(state: WebState) -> Router {
    Router::new()
        // Public pages
        .route("/", get(routes::public::home))
        .route("/federal", get(routes::public::federal))
        .route("/state", get(routes::public::state_page))
        .route("/election/{slug}", get(routes::public::election))
        .route("/find", get(routes::public::find))
        .route("/receipt/{id}", get(routes::public::receipt))
        .route(
            "/receipt/{id}/fragment",
            get(routes::public::receipt_fragment),
        )
        .route("/method", get(routes::public::method))
        .route("/privacy", get(routes::public::privacy))
        .route("/terms", get(routes::public::terms))
        .route("/archive", get(routes::public::archive))
        .route("/vote", post(routes::vote::submit))
        // Fragments refreshed by app.js
        .route("/partials/grid/{scope}", get(routes::partials::grid))
        .route(
            "/partials/tally/{slug}",
            get(routes::partials::tally_fragment),
        )
        // Payments
        .route("/api/paystack/webhook", post(routes::payments::webhook))
        .route("/api/paystack/callback", get(routes::payments::callback))
        // JSON API
        .route("/api/health", get(routes::api::health))
        .route("/api/health/ready", get(routes::api::ready))
        .route("/api/metrics", get(routes::api::metrics))
        .route("/api/config", get(routes::api::public_config))
        .route("/api/terms", get(routes::api::terms_json))
        .route("/api/elections", get(routes::api::list_elections))
        .route("/api/elections/{slug}", get(routes::api::get_election))
        .route("/api/elections/{slug}/tally", get(routes::api::get_tally))
        .route("/api/tallies", get(routes::api::list_tallies))
        .route("/api/vote/init", post(routes::api::vote_init_json))
        .route("/api/receipt/{id}", get(routes::api::get_receipt))
        // Admin console
        .route("/admin", get(routes::admin::dashboard))
        .route("/admin/login", post(routes::admin::login))
        .route("/admin/logout", post(routes::admin::logout))
        .route("/admin/settings", post(routes::admin::set_setting))
        .route("/admin/rosters/verify", post(routes::admin::verify_rosters))
        .route(
            "/admin/elections/{slug}/roster",
            post(routes::admin::set_roster),
        )
        .route(
            "/admin/elections/{slug}/close",
            post(routes::admin::close_election),
        )
        .route(
            "/admin/elections/{slug}/reopen",
            post(routes::admin::reopen_election),
        )
        .route("/admin/refunds/retry", post(routes::admin::refund_retry))
        .route("/admin/refunds/check", post(routes::admin::refund_check))
        .route(
            "/admin/refunds/surplus",
            post(routes::admin::refund_surplus),
        )
        .route("/admin/lookup", post(routes::admin::lookup))
        .route("/admin/accounts", post(routes::admin::create_account))
        .route(
            "/admin/secrets/paystack",
            post(routes::admin::save_paystack_keys),
        )
        .route(
            "/admin/secrets/paystack/clear",
            post(routes::admin::clear_paystack_keys),
        )
        .route(
            "/admin/secrets/google",
            post(routes::admin::save_google_config),
        )
        .route(
            "/admin/secrets/google/clear",
            post(routes::admin::clear_google_config),
        )
        .route("/admin/auth/google", get(routes::admin::google_start))
        .route(
            "/admin/auth/google/callback",
            get(routes::admin::google_callback),
        )
        .route("/admin/password", post(routes::admin::change_password))
        .route(
            "/admin/accounts/{id}/active",
            post(routes::admin::set_account_active),
        )
        // Assets and metadata
        .route("/assets/app.css", get(routes::assets::app_css))
        .route("/assets/app.js", get(routes::assets::app_js))
        .route("/favicon.svg", get(routes::assets::favicon))
        .route("/og-image.png", get(routes::assets::og_image))
        .route("/robots.txt", get(routes::meta::robots))
        .route("/sitemap.xml", get(routes::meta::sitemap))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .layer(axum::middleware::from_fn(http::security_headers))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
