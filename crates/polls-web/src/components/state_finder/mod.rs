use maud::{Html, html};

pub mod logic;
pub use logic::FinderPoll;

pub fn render(polls: &[FinderPoll], query: &str) -> Html {
    let status = logic::build_status(query, logic::filter(polls, query).len(), polls.len());
    html! {
        search class="state-finder" {
            form class="state-finder-form" action="/state" method="get" role="search" {
                label class="field-label" for="state-query" { "Find your state" }
                p class="state-finder-hint" id="state-hint" {
                    "Type the name as you say it — Lagos, Kano, Rivers. Matching ballots appear as you type on the state page."
                }
                div class="state-finder-row" {
                    input class="input" id="state-query" name="q" type="search" value=(query) placeholder="Search states" autocomplete="off" autocapitalize="none" spellcheck="false" aria-describedby="state-hint state-status";
                    button type="submit" class="button button-dark" { "Find my state " span aria-hidden="true" { "→" } }
                }
                p class="state-finder-status" id="state-status" role="status" { (status) }
            }
            div class="state-finder-actions" {
                a class="button button-outline" href="/state" { "Browse all " (polls.len()) " governorship races " span aria-hidden="true" { "→" } }
            }
        }
    }
}
