use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use polls_core::domain::RosterStatus;
use polls_core::ratelimit::Namespace;
use polls_core::time::now_unix;
use polls_service::metrics::Metrics;
use polls_service::{
    ServiceError, admin as admin_service, google as google_service, refunds as refund_service,
    secrets as secrets_service,
};
use polls_store::admin::SessionRow;
use polls_store::refunds::PaymentLookup;
use serde::Deserialize;

use crate::components::admin_console::{self, logic as admin_logic, types::DashboardData};
use crate::http::{
    admin_cookie, admin_token, clear_admin_cookie, client_key, html_error, html_error_with_link,
    html_rate_limited, internal_error, page_response, redirect,
};
use crate::routes::data::RaceKind;
use crate::shared::layout::PageMeta;
use crate::state::WebState;

const AUDIT_PER_PAGE: i64 = 20;
const ELECTIONS_PER_PAGE: i64 = 30;

#[derive(Debug, Deserialize)]
pub struct DashboardQuery {
    #[serde(default)]
    pub notice: Option<String>,
    #[serde(default)]
    pub page: Option<i64>,
    #[serde(default)]
    pub epage: Option<i64>,
    #[serde(default)]
    pub etype: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LoginForm {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct CsrfForm {
    pub _csrf: String,
}

#[derive(Debug, Deserialize)]
pub struct SettingForm {
    pub _csrf: String,
    pub key: String,
    pub enabled: String,
}

#[derive(Debug, Deserialize)]
pub struct RosterForm {
    pub _csrf: String,
    pub status: String,
}

#[derive(Debug, Deserialize)]
pub struct ReceiptForm {
    pub _csrf: String,
    pub receipt_id: String,
}

#[derive(Debug, Deserialize)]
pub struct LookupForm {
    pub _csrf: String,
    pub reference: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateAccountForm {
    pub _csrf: String,
    pub username: String,
    pub password: String,
    pub password_confirm: String,
}

#[derive(Debug, Deserialize)]
pub struct PasswordForm {
    pub _csrf: String,
    pub current_password: String,
    pub new_password: String,
    pub new_password_confirm: String,
}

#[derive(Debug, Deserialize)]
pub struct ActiveForm {
    pub _csrf: String,
    pub active: String,
}

#[derive(Debug, Deserialize)]
pub struct PaystackKeysForm {
    pub _csrf: String,
    pub secret_key: String,
    #[serde(default)]
    pub public_key: String,
}

#[derive(Debug, Deserialize)]
pub struct GoogleConfigForm {
    pub _csrf: String,
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default)]
    pub allowed_emails: String,
}

#[derive(Debug, Deserialize)]
pub struct ClearSecretForm {
    pub _csrf: String,
    pub target: String,
}

#[derive(Debug, Deserialize)]
pub struct BulkRosterForm {
    pub _csrf: String,
    pub kind: String,
}

#[derive(Debug, Deserialize)]
pub struct GoogleCallbackQuery {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

fn admin_meta() -> PageMeta<'static> {
    PageMeta::new(
        "Admin operations",
        "Restricted operations console for The Polls.",
        "/admin",
    )
    .noindex()
}

fn parse_bool(value: &str) -> bool {
    matches!(value.trim(), "true" | "1" | "on" | "yes")
}

async fn login_response(
    state: &WebState,
    status: StatusCode,
    error: Option<&str>,
    notice: Option<&str>,
) -> Response {
    let google_enabled = state.app.effective_config().await.google_login_configured();
    let content = admin_console::login_page(error, notice, google_enabled);
    page_response(state, status, &admin_meta(), content)
}

struct DashboardRender<'a> {
    token: &'a str,
    session: &'a SessionRow,
    page: i64,
    elections_page: i64,
    elections_kind: String,
    notice: Option<&'a str>,
    error: Option<&'a str>,
    lookup: Option<&'a PaymentLookup>,
    status: StatusCode,
}

impl<'a> DashboardRender<'a> {
    fn new(token: &'a str, session: &'a SessionRow, status: StatusCode) -> Self {
        Self {
            token,
            session,
            page: 1,
            elections_page: 1,
            elections_kind: "all".into(),
            notice: None,
            error: None,
            lookup: None,
            status,
        }
    }
}

async fn render_dashboard_response(
    state: &WebState,
    view: DashboardRender<'_>,
) -> Result<Response, ServiceError> {
    let app = &state.app;
    let mut overview = admin_service::overview(app, view.session).await?;
    let kind_filter = if view.elections_kind == "all" {
        None
    } else {
        RaceKind::from_key(&view.elections_kind)
    };
    let mut all_elections = std::mem::take(&mut overview.elections);
    if let Some(kind) = kind_filter {
        all_elections.retain(|row| RaceKind::of(&row.slug) == kind);
    }
    let elections_total = all_elections.len();
    let elections_pages =
        ((elections_total as i64 + ELECTIONS_PER_PAGE - 1) / ELECTIONS_PER_PAGE).max(1);
    let elections_page = view.elections_page.clamp(1, elections_pages);
    let start = ((elections_page - 1) * ELECTIONS_PER_PAGE) as usize;
    overview.elections = all_elections
        .into_iter()
        .skip(start)
        .take(ELECTIONS_PER_PAGE as usize)
        .collect();
    let refunds = refund_service::refund_queue(app).await?;
    let accounts = admin_service::list_accounts(app).await?;
    let (audit, audit_total) = admin_service::audit_page(app, view.page, AUDIT_PER_PAGE).await?;
    let risk_signals = polls_store::admin::risk_signals(&app.db).await?;
    let secrets = secrets_service::secrets_view(app).await?;
    let csrf = admin_service::csrf_token_for(app, view.token)?;
    let data = DashboardData {
        overview: &overview,
        refunds: &refunds,
        accounts: &accounts,
        audit: &audit,
        audit_total,
        audit_page: view.page,
        risk_signals: &risk_signals,
        secrets: &secrets,
        lookup: view.lookup,
        csrf: &csrf,
        username: &view.session.username,
        notice: view.notice,
        error: view.error,
        audit_per_page: AUDIT_PER_PAGE,
        elections_total,
        elections_pages,
        elections_page,
        elections_kind: &view.elections_kind,
        elections_per_page: ELECTIONS_PER_PAGE,
    };
    let content = admin_console::dashboard(&data);
    Ok(page_response(state, view.status, &admin_meta(), content))
}

pub async fn dashboard(
    State(state): State<WebState>,
    headers: HeaderMap,
    Query(query): Query<DashboardQuery>,
) -> Response {
    let Some(token) = admin_token(&headers) else {
        let notice = query
            .notice
            .as_deref()
            .and_then(admin_logic::notice_message);
        return login_response(&state, StatusCode::OK, None, notice).await;
    };
    let session = match admin_service::authenticate(&state.app, &token, None, false).await {
        Ok(session) => session,
        Err(ServiceError::Unauthorized(_)) => {
            return login_response(
                &state,
                StatusCode::OK,
                Some("Your session expired or was ended. Sign in again."),
                None,
            )
            .await;
        }
        Err(error) => return internal_error(&state, error),
    };
    let page = query.page.unwrap_or(1).max(1);
    let elections_kind = query
        .etype
        .as_deref()
        .filter(|kind| *kind == "all" || RaceKind::from_key(kind).is_some())
        .unwrap_or("all")
        .to_owned();
    let view = DashboardRender {
        page,
        elections_page: query.epage.unwrap_or(1).max(1),
        elections_kind,
        notice: query.notice.as_deref(),
        ..DashboardRender::new(&token, &session, StatusCode::OK)
    };
    match render_dashboard_response(&state, view).await {
        Ok(response) => response,
        Err(error) => internal_error(&state, error),
    }
}

pub async fn login(
    State(state): State<WebState>,
    headers: HeaderMap,
    peer: crate::http::PeerAddr,
    Form(form): Form<LoginForm>,
) -> Response {
    let ip = client_key(&headers, peer.0, state.app.config.trusted_proxy_hops);
    if let Err(limited) = state.limits.check(Namespace::AdminLogin, &ip) {
        Metrics::inc(&state.app.metrics.rate_limited);
        return html_rate_limited(&state, limited.retry_after);
    }
    match admin_service::login(&state.app, &form.username, &form.password).await {
        Ok(result) => {
            let mut response = redirect("/admin?notice=signed_in");
            if let Ok(value) =
                HeaderValue::from_str(&admin_cookie(&result.token, state.app.config.cookie_secure))
            {
                response.headers_mut().insert(header::SET_COOKIE, value);
            }
            response
        }
        Err(ServiceError::Unauthorized(_)) => {
            login_response(
                &state,
                StatusCode::UNAUTHORIZED,
                Some("Invalid credentials."),
                None,
            )
            .await
        }
        Err(ServiceError::Config(message)) => html_error(
            &state,
            StatusCode::SERVICE_UNAVAILABLE,
            "Admin console unavailable",
            &message,
        ),
        Err(error) => internal_error(&state, error),
    }
}

async fn require_admin(
    state: &WebState,
    headers: &HeaderMap,
    csrf: &str,
) -> Result<(String, SessionRow), Response> {
    let Some(token) = admin_token(headers) else {
        return Err(redirect("/admin"));
    };
    match admin_service::authenticate(&state.app, &token, Some(csrf), true).await {
        Ok(session) => Ok((token, session)),
        Err(ServiceError::Unauthorized(_)) => Err(redirect("/admin")),
        Err(ServiceError::Forbidden(message)) => Err(html_error_with_link(
            state,
            StatusCode::FORBIDDEN,
            "Request could not be verified",
            &format!("{message}. Reload the console and try again."),
            "/admin",
            "Back to the console",
        )),
        Err(ServiceError::Config(message)) => Err(html_error(
            state,
            StatusCode::SERVICE_UNAVAILABLE,
            "Admin console unavailable",
            &message,
        )),
        Err(error) => Err(internal_error(state, error)),
    }
}

async fn fail_dashboard(
    state: &WebState,
    token: &str,
    session: &SessionRow,
    error: ServiceError,
) -> Response {
    match error {
        ServiceError::Store(_) | ServiceError::Internal(_) => internal_error(state, error),
        other => {
            let status =
                StatusCode::from_u16(other.http_status()).unwrap_or(StatusCode::BAD_REQUEST);
            let message = other.to_string();
            let view = DashboardRender {
                error: Some(&message),
                ..DashboardRender::new(token, session, status)
            };
            match render_dashboard_response(state, view).await {
                Ok(response) => response,
                Err(error) => internal_error(state, error),
            }
        }
    }
}

fn notice_redirect(code: &str, anchor: &str) -> Response {
    redirect(&format!("/admin?notice={code}#{anchor}"))
}

fn refund_notice(outcome: refund_service::RefundOutcome) -> &'static str {
    match outcome {
        refund_service::RefundOutcome::Processed => "refund_processed",
        refund_service::RefundOutcome::NeedsAttention => "refund_needs_attention",
        refund_service::RefundOutcome::Submitted | refund_service::RefundOutcome::AlreadyDone => {
            "refund_submitted"
        }
        refund_service::RefundOutcome::InProgress | refund_service::RefundOutcome::NoClaim => {
            "refund_submitted"
        }
    }
}

pub async fn logout(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(form): Form<CsrfForm>,
) -> Response {
    let (token, _session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    if let Err(error) = admin_service::logout(&state.app, &token).await {
        return internal_error(&state, error);
    }
    let mut response = redirect("/admin?notice=signed_out");
    if let Ok(value) = HeaderValue::from_str(&clear_admin_cookie(state.app.config.cookie_secure)) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}

pub async fn set_setting(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(form): Form<SettingForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    match admin_service::set_setting(&state.app, &session, &form.key, parse_bool(&form.enabled))
        .await
    {
        Ok(()) => notice_redirect("setting_saved", "settings"),
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}

pub async fn set_roster(
    State(state): State<WebState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    Form(form): Form<RosterForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let Some(status) = RosterStatus::parse(&form.status) else {
        return fail_dashboard(
            &state,
            &token,
            &session,
            ServiceError::Validation("Unknown roster status".into()),
        )
        .await;
    };
    match admin_service::set_roster(&state.app, &session, &slug, status).await {
        Ok(()) => notice_redirect("roster_saved", "elections"),
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}

pub async fn close_election(
    State(state): State<WebState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    Form(form): Form<CsrfForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    match admin_service::force_close(&state.app, &session, &slug).await {
        Ok(()) => notice_redirect("closed", "elections"),
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}

pub async fn reopen_election(
    State(state): State<WebState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    Form(form): Form<CsrfForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    match admin_service::reopen(&state.app, &session, &slug).await {
        Ok(()) => notice_redirect("reopened", "elections"),
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}

pub async fn refund_retry(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(form): Form<ReceiptForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    match refund_service::retry_full_refund(&state.app, form.receipt_id.trim(), now_unix()).await {
        Ok(outcome) => notice_redirect(refund_notice(outcome), "refunds"),
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}

pub async fn refund_check(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(form): Form<ReceiptForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    match refund_service::check_refund_for_receipt(&state.app, form.receipt_id.trim(), now_unix())
        .await
    {
        Ok(_status) => notice_redirect("refund_checked", "refunds"),
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}

pub async fn refund_surplus(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(form): Form<ReceiptForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    match refund_service::refund_surplus(&state.app, form.receipt_id.trim(), now_unix()).await {
        Ok(outcome) => {
            let code = match outcome {
                refund_service::RefundOutcome::Processed => "refund_processed",
                refund_service::RefundOutcome::NeedsAttention => "refund_needs_attention",
                _ => "surplus_refunded",
            };
            notice_redirect(code, "refunds")
        }
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}

pub async fn lookup(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(form): Form<LookupForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    match admin_service::lookup_payment(&state.app, &session, &form.reference).await {
        Ok(Some(lookup)) => {
            let view = DashboardRender {
                lookup: Some(&lookup),
                ..DashboardRender::new(&token, &session, StatusCode::OK)
            };
            match render_dashboard_response(&state, view).await {
                Ok(response) => response,
                Err(error) => internal_error(&state, error),
            }
        }
        Ok(None) => {
            let view = DashboardRender {
                error: Some("Payment reference not found."),
                ..DashboardRender::new(&token, &session, StatusCode::NOT_FOUND)
            };
            match render_dashboard_response(&state, view).await {
                Ok(response) => response,
                Err(error) => internal_error(&state, error),
            }
        }
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}

pub async fn create_account(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(form): Form<CreateAccountForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    if form.password != form.password_confirm {
        return fail_dashboard(
            &state,
            &token,
            &session,
            ServiceError::Validation("Passwords do not match.".into()),
        )
        .await;
    }
    match admin_service::create_account(&state.app, &session, &form.username, &form.password).await
    {
        Ok(_id) => notice_redirect("account_created", "accounts"),
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}

pub async fn set_account_active(
    State(state): State<WebState>,
    Path(target_id): Path<i64>,
    headers: HeaderMap,
    Form(form): Form<ActiveForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    match admin_service::set_account_active(
        &state.app,
        &session,
        target_id,
        parse_bool(&form.active),
    )
    .await
    {
        Ok(()) => notice_redirect("account_updated", "accounts"),
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}

pub async fn change_password(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(form): Form<PasswordForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    if form.new_password != form.new_password_confirm {
        return fail_dashboard(
            &state,
            &token,
            &session,
            ServiceError::Validation("New passwords do not match.".into()),
        )
        .await;
    }
    match admin_service::change_password(
        &state.app,
        &session,
        &token,
        &form.current_password,
        &form.new_password,
    )
    .await
    {
        Ok(()) => notice_redirect("password_changed", "accounts"),
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}

pub async fn save_paystack_keys(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(form): Form<PaystackKeysForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    match secrets_service::save_paystack_keys(
        &state.app,
        &session,
        &form.secret_key,
        &form.public_key,
    )
    .await
    {
        Ok(()) => notice_redirect("keys_saved", "secrets"),
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}

pub async fn clear_paystack_keys(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(form): Form<ClearSecretForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    if form.target != "paystack" {
        return fail_dashboard(
            &state,
            &token,
            &session,
            ServiceError::Validation("Unknown secret target".into()),
        )
        .await;
    }
    match secrets_service::clear_paystack_keys(&state.app, &session).await {
        Ok(()) => notice_redirect("keys_removed", "secrets"),
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}

pub async fn save_google_config(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(form): Form<GoogleConfigForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    match secrets_service::save_google_config(
        &state.app,
        &session,
        &form.client_id,
        &form.client_secret,
        &form.allowed_emails,
    )
    .await
    {
        Ok(()) => notice_redirect("google_saved", "secrets"),
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}

pub async fn clear_google_config(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(form): Form<ClearSecretForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    if form.target != "google" {
        return fail_dashboard(
            &state,
            &token,
            &session,
            ServiceError::Validation("Unknown secret target".into()),
        )
        .await;
    }
    match secrets_service::clear_google_config(&state.app, &session).await {
        Ok(()) => notice_redirect("google_removed", "secrets"),
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}

pub async fn google_start(
    State(state): State<WebState>,
    headers: HeaderMap,
    peer: crate::http::PeerAddr,
) -> Response {
    let ip = client_key(&headers, peer.0, state.app.config.trusted_proxy_hops);
    if let Err(limited) = state.limits.check(Namespace::AdminOAuth, &ip) {
        Metrics::inc(&state.app.metrics.rate_limited);
        return html_rate_limited(&state, limited.retry_after);
    }
    match google_service::start_login(&state.app).await {
        Ok(url) => redirect(&url),
        Err(ServiceError::Config(message)) => {
            login_response(
                &state,
                StatusCode::SERVICE_UNAVAILABLE,
                Some(&message),
                None,
            )
            .await
        }
        Err(error) => internal_error(&state, error),
    }
}

pub async fn google_callback(
    State(state): State<WebState>,
    headers: HeaderMap,
    peer: crate::http::PeerAddr,
    Query(query): Query<GoogleCallbackQuery>,
) -> Response {
    let ip = client_key(&headers, peer.0, state.app.config.trusted_proxy_hops);
    if let Err(limited) = state.limits.check(Namespace::AdminOAuth, &ip) {
        Metrics::inc(&state.app.metrics.rate_limited);
        return html_rate_limited(&state, limited.retry_after);
    }
    if let Some(error) = query.error.as_deref() {
        let message = if error == "access_denied" {
            "Google sign-in was cancelled."
        } else {
            "Google sign-in did not complete."
        };
        return login_response(&state, StatusCode::UNAUTHORIZED, Some(message), None).await;
    }
    let (Some(code), Some(oauth_state)) = (
        query.code.as_deref().filter(|c| !c.trim().is_empty()),
        query.state.as_deref().filter(|s| !s.trim().is_empty()),
    ) else {
        return login_response(
            &state,
            StatusCode::BAD_REQUEST,
            Some("Google sign-in response was incomplete. Try again."),
            None,
        )
        .await;
    };
    match google_service::finish_login(&state.app, code, oauth_state).await {
        Ok(result) => {
            let mut response = redirect("/admin?notice=signed_in");
            if let Ok(value) =
                HeaderValue::from_str(&admin_cookie(&result.token, state.app.config.cookie_secure))
            {
                response.headers_mut().insert(header::SET_COOKIE, value);
            }
            response
        }
        Err(ServiceError::Unauthorized(message)) | Err(ServiceError::Forbidden(message)) => {
            let status = if message.contains("allowlist") || message.contains("disabled") {
                StatusCode::FORBIDDEN
            } else {
                StatusCode::UNAUTHORIZED
            };
            login_response(&state, status, Some(&message), None).await
        }
        Err(ServiceError::Config(message)) => {
            login_response(
                &state,
                StatusCode::SERVICE_UNAVAILABLE,
                Some(&message),
                None,
            )
            .await
        }
        Err(error) => internal_error(&state, error),
    }
}

pub async fn verify_rosters(
    State(state): State<WebState>,
    headers: HeaderMap,
    Form(form): Form<BulkRosterForm>,
) -> Response {
    let (token, session) = match require_admin(&state, &headers, &form._csrf).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    match admin_service::set_roster_bulk(
        &state.app,
        &session,
        form.kind.trim(),
        RosterStatus::Ready,
    )
    .await
    {
        Ok(_) => redirect(&format!(
            "/admin?notice=rosters_verified&etype={}#elections",
            form.kind.trim()
        )),
        Err(error) => fail_dashboard(&state, &token, &session, error).await,
    }
}
