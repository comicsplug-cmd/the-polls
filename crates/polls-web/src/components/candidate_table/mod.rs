use maud::{Html, html};
use polls_core::domain::Candidate;

pub fn render(candidates: &[Candidate], source_url: &str, source_label: &str) -> Html {
    if candidates.is_empty() {
        return html! {
            div class="pending-roster" {
                p { "The candidate roster is withheld while the official INEC list is transcribed and checked." }
                a class="text-link" href=(source_url) target="_blank" rel="noopener noreferrer" { (source_label) " ↗" }
            }
        };
    }
    html! {
        div class="table-wrap candidate-table-wrap" role="region" aria-label="Candidate tickets table" tabindex="0" {
            table class="data-table candidate-table" {
                caption class="sr-only" { "Candidate tickets on this ballot" }
                thead {
                    tr {
                        th scope="col" { "Party" }
                        th scope="col" { "Candidate" }
                        th scope="col" { "Running mate" }
                    }
                }
                tbody {
                    @for candidate in candidates {
                        tr {
                            td { span class="party-tag" { (candidate.party) } }
                            td class="candidate-name" { (candidate.name) }
                            td { (candidate.running_mate.as_deref().unwrap_or("Not listed")) }
                        }
                    }
                }
            }
        }
        p class="source-note" {
            "Names and party affiliations follow the linked INEC source list and remain subject to final roster verification. "
            a class="text-link" href=(source_url) target="_blank" rel="noopener noreferrer" { (source_label) " ↗" }
        }
    }
}
