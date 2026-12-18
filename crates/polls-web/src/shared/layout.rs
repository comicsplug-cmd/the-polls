//! Page shell: head metadata, header, footer and shared banners.

use maud::{DOCTYPE, Html, html};
use polls_core::config::Config;

use crate::components::{site_footer, site_header};

pub struct PageMeta<'a> {
    pub title: &'a str,
    pub description: &'a str,
    pub canonical_path: &'a str,
    pub noindex: bool,
}

impl<'a> PageMeta<'a> {
    pub fn new(title: &'a str, description: &'a str, canonical_path: &'a str) -> Self {
        Self {
            title,
            description,
            canonical_path,
            noindex: false,
        }
    }

    pub fn noindex(mut self) -> Self {
        self.noindex = true;
        self
    }
}

pub fn absolute_url(config: &Config, path: &str) -> String {
    let base = config.public_base_url.trim_end_matches('/');
    if path.starts_with("http://") || path.starts_with("https://") {
        return path.to_owned();
    }
    if path.starts_with('/') {
        format!("{base}{path}")
    } else {
        format!("{base}/{path}")
    }
}

pub fn full_title(title: &str) -> String {
    if title.is_empty() {
        "The Polls — Civic Record".to_owned()
    } else if title.contains("The Polls") {
        title.to_owned()
    } else {
        format!("{title} | The Polls")
    }
}

/// Render the complete document for a public or admin page.
pub fn page(config: &Config, meta: &PageMeta<'_>, content: Html) -> Html {
    let canonical = absolute_url(config, meta.canonical_path);
    let og_image = absolute_url(config, "/og-image.png");
    let title = full_title(meta.title);
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover";
                title { (title) }
                meta name="description" content=(meta.description);
                meta name="theme-color" content="#07301f";
                @if meta.noindex {
                    meta name="robots" content="noindex, nofollow, noarchive";
                }
                link rel="canonical" href=(canonical);
                link rel="icon" href="/favicon.svg" type="image/svg+xml";
                meta property="og:type" content="website";
                meta property="og:site_name" content="The Polls";
                meta property="og:locale" content="en_NG";
                meta property="og:title" content=(title);
                meta property="og:description" content=(meta.description);
                meta property="og:url" content=(canonical);
                meta property="og:image" content=(og_image);
                meta name="twitter:card" content="summary_large_image";
                meta name="twitter:title" content=(title);
                meta name="twitter:description" content=(meta.description);
                meta name="twitter:image" content=(og_image);
                link rel="stylesheet" href="/assets/app.css";
                script src="/assets/app.js" defer {}
            }
            body {
                div class="site-shell" {
                    a class="skip-link" href="#main-content" { "Skip to content" }
                    div class="mock-spine" aria-hidden="true" { span { "Not INEC · Independent public mock poll" } }
                    (site_header::render())
                    main id="main-content" {
                        (content)
                    }
                    (site_footer::render(config))
                }
            }
        }
    }
}

pub fn demo_banner(demo: bool) -> Html {
    if !demo {
        return Html::default();
    }
    html! {
        div class="demo-banner wrap" role="status" {
            strong { "TEST MODE" }
            " Paystack test keys only. You can walk the full ballot → payment → receipt loop, but no real money moves and these counts are not a live result."
        }
    }
}

pub fn error_page(
    config: &Config,
    title: &str,
    message: &str,
    back_href: &str,
    back_label: &str,
) -> Html {
    page(
        config,
        &PageMeta::new(title, message, "/").noindex(),
        html! {
            section class="document-page wrap-narrow" {
                p class="eyebrow" { "SOMETHING WENT WRONG" }
                h1 { (title) }
                p class="document-lead" { (message) }
                div class="receipt-actions" {
                    a class="button button-dark" href=(back_href) { (back_label) }
                }
            }
        },
    )
}
