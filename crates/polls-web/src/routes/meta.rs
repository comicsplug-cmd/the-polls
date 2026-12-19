use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use polls_store::elections;

use crate::state::WebState;

pub async fn robots(State(state): State<WebState>) -> Response {
    let base = state.app.config.public_base_url.trim_end_matches('/');
    let body = format!(
        "User-agent: *\nAllow: /\nDisallow: /admin\nDisallow: /admin/\nDisallow: /find\nDisallow: /find/\nDisallow: /receipt\nDisallow: /receipt/\nDisallow: /api/\nDisallow: /partials/\nSitemap: {base}/sitemap.xml\n"
    );
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        body,
    )
        .into_response()
}

pub async fn sitemap(State(state): State<WebState>) -> Response {
    let base = state.app.config.public_base_url.trim_end_matches('/');
    let mut urls = vec![
        format!("{base}/"),
        format!("{base}/federal"),
        format!("{base}/state"),
        format!("{base}/method"),
        format!("{base}/archive"),
        format!("{base}/privacy"),
        format!("{base}/terms"),
    ];
    match elections::list_elections(&state.app.db).await {
        Ok(rows) => {
            for election in rows {
                urls.push(format!("{base}/election/{}", election.slug));
            }
        }
        Err(error) => {
            tracing::error!(%error, "sitemap could not list elections");
        }
    }
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    for url in urls {
        xml.push_str("  <url><loc>");
        xml.push_str(&escape_xml(&url));
        xml.push_str("</loc></url>\n");
    }
    xml.push_str("</urlset>\n");
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/xml; charset=utf-8")],
        xml,
    )
        .into_response()
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
