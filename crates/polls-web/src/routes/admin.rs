use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use polls_core::domain::RosterStatus;
use polls_core::ratelimit::Namespace;
use polls_core::time::now_unix;
use polls_service::metrics::Metrics;
use polls_service::{ServiceError, admin as admin_service, refunds as refund_service};
use polls_store::admin::SessionRow;
use polls_store::refunds::PaymentLookup;
use serde::Deserialize;

use crate::components::admin_console::{self, logic as admin_logic, types::DashboardData};
use crate::http::{
    admin_cookie, admin_token, clear_admin_cookie, client_key, html_error, html_error_with_link,
    html_rate_limited, internal_error, page_response, redirect,
};
use crate::shared::layout::PageMeta;
use crate::state::WebState;

const AUDIT_PER_PAGE: i64 = 20;

#[derive(Debug, Deserialize)]
pub struct DashboardQuery {
    #[serde(default)]
    pub notice: Option<String>,
    #[serde(default)]
    pub page: Option<i64>,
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

fn login_response(
    state: &WebState,
    status: StatusCode,
    error: Option<&str>,
    notice: Option<&str>,
) -> Response {
    let content = admin_console::login_page(error, notice);
    page_response(state, status, &admin_meta(), content)
}

struct DashboardRender<'a> {
    token: &'a str,
    session: &'a SessionRow,
    page: i64,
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
    let overview = admin_service::overview(app, view.session).await?;
    let refunds = refund_service::refund_queue(app).await?;
    let accounts = admin_service::list_accounts(app).await?;
    let (audit, audit_total) = admin_service::audit_page(app, view.page, AUDIT_PER_PAGE).await?;
    let risk_signals = polls_store::admin::risk_signals(&app.db).await?;
    let csrf = admin_service::csrf_token_for(app, view.token)?;
    let data = DashboardData {
        overview: &overview,
        refunds: &refunds,
        accounts: &accounts,
        audit: &audit,
        audit_total,
        audit_page: view.page,
        risk_signals: &risk_signals,
        lookup: view.lookup,
        csrf: &csrf,
        username: &view.session.username,
        notice: view.notice,
        error: view.error,
        audit_per_page: AUDIT_PER_PAGE,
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
        return login_response(&state, StatusCode::OK, None, notice);
    };
    let session = match admin_service::authenticate(&state.app, &token, None, false).await {
        Ok(session) => session,
        Err(ServiceError::Unauthorized(_)) => {
            return login_response(
                &state,
                StatusCode::OK,
                Some("Your session expired or was ended. Sign in again."),
                None,
            );
        }
        Err(error) => return internal_error(&state, error),
    };
    let page = query.page.unwrap_or(1).max(1);
    let view = DashboardRender {
        page,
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
        Err(ServiceError::Unauthorized(_)) => login_response(
            &state,
            StatusCode::UNAUTHORIZED,
            Some("Invalid credentials."),
            None,
        ),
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
