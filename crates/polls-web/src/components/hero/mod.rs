use maud::{Html, html};

pub struct HeroData<'a> {
    pub featured_href: &'a str,
    pub featured_label: &'a str,
    pub voting_open: bool,
    pub window_eyebrow: &'a str,
    pub window_line_1: &'a str,
    pub window_line_2: &'a str,
    pub note_copy: &'a str,
    pub closing_label: &'a str,
}

pub fn render(data: &HeroData<'_>) -> Html {
    html! {
        section class="hero wrap" {
            div class="hero-copy" {
                p class="eyebrow" { "2027 · NIGERIA" }
                h1 { "Cast your ballot." br; "Follow the " em { "count." } }
                p class="hero-deck" {
                    "Choose an election, select one candidate, and follow the public standings. The Polls is an independent mock poll, not an official election."
                }
                div class="hero-actions" {
                    a class="button button-dark" href=(data.featured_href) { (data.featured_label) " " span aria-hidden="true" { "→" } }
                    a class="text-link" href="/method" { "How the count works " span aria-hidden="true" { "↗" } }
                }
            }
            aside class="hero-note" aria-label="Poll window" {
                span class="note-index" { "2026 / 27" }
                div class="note-rule" {}
                p class="eyebrow" { (data.window_eyebrow) }
                strong { (data.window_line_1) br; (data.window_line_2) }
                span class="note-year" { "WEST AFRICA TIME" }
                p class="note-copy" { (data.note_copy) }
            }
        }
        section class="trust-strip on-dark" aria-label="How participation works" {
            div { span { "01" } "Choose an election" }
            div { span { "02" } "Pick one candidate" }
            div { span { "03" } @if data.voting_open { "Pay securely" } @else { "Pay securely when open" } }
            div { span { "04" } "Follow the live count" }
        }
    }
}
