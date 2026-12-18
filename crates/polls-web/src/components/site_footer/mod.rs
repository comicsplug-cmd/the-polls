use maud::{Html, html};
use polls_core::config::Config;

pub fn render(config: &Config) -> Html {
    let support = format!("mailto:{}", config.support_email);
    html! {
        footer class="site-footer on-dark" {
            div class="site-footer-inner" {
                div {
                    div class="footer-brand" { "THE POLLS " span { "·" } " NOT INEC " span { "·" } " A PUBLIC MOCK POLL" }
                    p { "The Polls is an independent mock poll. It is not INEC, not an official election, and not a scientific poll." }
                    p class="footer-meta" { "Operated by " (config.operator_name) " · " a href=(support) { (config.support_email) } }
                }
                nav aria-label="Footer navigation" {
                    a href="/federal" { "Federal races" }
                    a href="/state" { "State races" }
                    a href="/archive" { "Archive" }
                    a href="/method" { "Methodology" }
                    a href="/privacy" { "Privacy" }
                    a href="/terms" { "Terms" }
                }
                small { "© 2026 The Polls · Nigeria" }
            }
        }
    }
}
