use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;

use crate::shared::assets;

fn asset(content_type: &'static str, body: impl Into<Body>) -> Response {
    let mut response = Response::new(body.into());
    *response.status_mut() = StatusCode::OK;
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=300"),
    );
    response
}

pub async fn app_css() -> Response {
    asset("text/css; charset=utf-8", assets::APP_CSS)
}

pub async fn app_js() -> Response {
    asset("text/javascript; charset=utf-8", assets::APP_JS)
}

pub async fn favicon() -> Response {
    asset("image/svg+xml", assets::FAVICON_SVG)
}

pub async fn og_image() -> Response {
    asset("image/png", assets::OG_IMAGE_PNG)
}
