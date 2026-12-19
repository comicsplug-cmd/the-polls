//! HTTP helpers: client identity, cookies, responses, security headers and
//! the stable JSON error contract.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::time::Duration;

use axum::extract::{ConnectInfo, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use maud::Html;
use polls_core::crypto::random_hex;
use polls_service::ServiceError;
use serde_json::json;

use crate::shared::layout::{self, PageMeta};
use crate::state::WebState;

/// Strict CSP: no inline scripts or styles. All JS/CSS is served from /assets.
pub const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'; upgrade-insecure-requests";

pub fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

/// Rate-limit bucket key: the rightmost trusted X-Forwarded-For entry (added by
/// the last proxy we operate), else the socket peer, else "unknown".
pub fn client_key(headers: &HeaderMap, peer: Option<SocketAddr>, trusted_hops: usize) -> String {
    let hops = trusted_hops.max(1);
    if let Some(list) = header_str(headers, "x-forwarded-for") {
        let parts: Vec<&str> = list
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        if let Some(value) = parts
            .len()
            .checked_sub(hops)
            .and_then(|index| parts.get(index))
        {
            return (*value).to_owned();
        }
    }
    peer.map(|address| address.ip().to_string())
        .unwrap_or_else(|| "unknown".into())
}

pub fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let cookie = header_str(headers, "cookie")?;
    cookie.split(';').find_map(|piece| {
        let piece = piece.trim();
        piece
            .strip_prefix(name)
            .and_then(|rest| rest.strip_prefix('='))
            .map(str::to_owned)
            .filter(|value| !value.is_empty())
    })
}

pub fn admin_token(headers: &HeaderMap) -> Option<String> {
    cookie_value(headers, "polls_admin")
}

/// Read the device token cookie, or mint a new one (returned with `true` so the
/// caller can set the cookie).
pub fn device_token(headers: &HeaderMap) -> (String, bool) {
    if let Some(token) = cookie_value(headers, "polls_device")
        && (16..=128).contains(&token.len())
    {
        return (token, false);
    }
    (random_hex::<24>(), true)
}

pub fn device_cookie(token: &str, secure: bool) -> String {
    format!(
        "polls_device={token}; Path=/; Max-Age=31536000; HttpOnly; SameSite=Lax{}",
        if secure { "; Secure" } else { "" }
    )
}

pub fn admin_cookie(token: &str, secure: bool) -> String {
    format!(
        "polls_admin={token}; Path=/admin; HttpOnly; SameSite=Strict; Max-Age=28800{}",
        if secure { "; Secure" } else { "" }
    )
}

pub fn clear_admin_cookie(secure: bool) -> String {
    format!(
        "polls_admin=; Path=/admin; HttpOnly; SameSite=Strict; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    )
}

pub fn html_response(status: StatusCode, body: Html) -> Response {
    (
        status,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body.into_string(),
    )
        .into_response()
}

pub fn page_response(
    state: &WebState,
    status: StatusCode,
    meta: &PageMeta<'_>,
    content: Html,
) -> Response {
    html_response(status, layout::page(&state.app.config, meta, content))
}

pub fn api_json(status: StatusCode, value: serde_json::Value) -> Response {
    let mut response = (status, axum::Json(value)).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

pub fn api_error(status: StatusCode, code: &str, message: &str) -> Response {
    api_json(status, json!({ "error": message, "code": code }))
}

pub fn api_service_error(error: ServiceError) -> Response {
    let status =
        StatusCode::from_u16(error.http_status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    if status.is_server_error() {
        tracing::error!(%error, "request failed");
    }
    api_error(status, error.code(), &error.to_string())
}

pub fn html_error(state: &WebState, status: StatusCode, title: &str, message: &str) -> Response {
    let body = layout::error_page(&state.app.config, title, message, "/", "Back to The Polls");
    html_response(status, body)
}

pub fn html_error_with_link(
    state: &WebState,
    status: StatusCode,
    title: &str,
    message: &str,
    href: &str,
    label: &str,
) -> Response {
    let body = layout::error_page(&state.app.config, title, message, href, label);
    html_response(status, body)
}

pub fn html_rate_limited(state: &WebState, retry_after: Duration) -> Response {
    let mut response = html_error(
        state,
        StatusCode::TOO_MANY_REQUESTS,
        "Too many requests",
        "Please wait a moment and try again.",
    );
    let seconds = retry_after.as_secs().max(1).to_string();
    if let Ok(value) = HeaderValue::from_str(&seconds) {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    response
}

pub fn api_rate_limited(retry_after: Duration) -> Response {
    let mut response = api_error(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limited",
        "Too many requests. Wait a moment and try again.",
    );
    let seconds = retry_after.as_secs().max(1).to_string();
    if let Ok(value) = HeaderValue::from_str(&seconds) {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    response
}

pub fn redirect(location: &str) -> Response {
    (StatusCode::SEE_OTHER, [(header::LOCATION, location)]).into_response()
}

pub fn internal_error(state: &WebState, error: impl std::fmt::Display) -> Response {
    tracing::error!(%error, "store or internal fault");
    html_error(
        state,
        StatusCode::INTERNAL_SERVER_ERROR,
        "That page could not be loaded.",
        "The count service hit a store fault. Nothing about an existing ballot or receipt has changed. Try again in a moment.",
    )
}

/// Add security headers to every response, including errors and assets.
pub async fn security_headers(request: Request, next: Next) -> Response {
    let path = request.uri().path().to_owned();
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP),
    );
    headers.insert(
        header::STRICT_TRANSPORT_SECURITY,
        HeaderValue::from_static("max-age=31536000; includeSubDomains"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::HeaderName::from_static("cross-origin-opener-policy"),
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        header::HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        header::HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=()"),
    );
    if path.starts_with("/assets/") {
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=300"),
        );
    } else if !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    if path.starts_with("/admin") || path.starts_with("/partials/") {
        headers.insert(
            header::HeaderName::from_static("x-robots-tag"),
            HeaderValue::from_static("noindex, nofollow, noarchive"),
        );
    }
    response
}

/// Socket peer address when the server was started with ConnectInfo. Returns
/// `None` in unit tests that call the router without a TCP connection.
pub struct PeerAddr(pub Option<SocketAddr>);

impl<S> FromRequestParts<S> for PeerAddr
where
    S: Send + Sync,
{
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(PeerAddr(
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|info| info.0),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_key_uses_rightmost_trusted_hop() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("1.1.1.1, 2.2.2.2"),
        );
        let peer: SocketAddr = "9.9.9.9:1234".parse().unwrap();
        assert_eq!(client_key(&headers, Some(peer), 1), "2.2.2.2");
        assert_eq!(client_key(&headers, Some(peer), 2), "1.1.1.1");
        assert_eq!(client_key(&HeaderMap::new(), Some(peer), 1), "9.9.9.9");
    }

    #[test]
    fn cookie_parsing_finds_named_value() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "cookie",
            HeaderValue::from_static("a=1; polls_admin=abc123; b=2"),
        );
        assert_eq!(
            cookie_value(&headers, "polls_admin").as_deref(),
            Some("abc123")
        );
        assert_eq!(cookie_value(&headers, "missing"), None);
    }

    #[test]
    fn admin_cookie_is_strict_and_scoped_to_admin() {
        let cookie = admin_cookie("tok", true);
        assert!(cookie.contains("Path=/admin"));
        assert!(cookie.contains("HttpOnly"));
        assert!(cookie.contains("SameSite=Strict"));
        assert!(cookie.contains("Secure"));
    }
}
