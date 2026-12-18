use maud::{Html, html};

pub fn render() -> Html {
    html! {
        header class="site-header" {
            a class="brand" href="/" aria-label="The Polls home" {
                svg class="brand-seal" viewBox="0 0 64 64" aria-hidden="true" focusable="false" {
                    circle cx="32" cy="32" r="30" fill="none" stroke="currentColor" stroke-width="2";
                    circle cx="32" cy="32" r="21" fill="none" stroke="currentColor" stroke-width="1.5";
                    text x="32" y="41" text-anchor="middle" class="brand-seal-initial" { "P" }
                }
                span {
                    "THE POLLS"
                    span class="brand-sub" { "NOT INEC · MOCK POLL" }
                }
            }
            nav class="main-nav" aria-label="Main navigation" {
                a href="/#federal" { "Polls" }
                a href="/federal" { "Federal" }
                a href="/state" { "State" }
                a href="/method" { "Method" }
                a href="/find" { "Find receipt" }
                a href="/archive" { "Archive" }
            }
        }
    }
}
