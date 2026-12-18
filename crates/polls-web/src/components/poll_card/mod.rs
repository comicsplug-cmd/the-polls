use maud::{Html, html};
use polls_core::domain::{Election, PollState, Tally};
use polls_core::time::{format_calendar_date, format_date_long};

use crate::components::tally::{self, TallyView};
use crate::shared::format::roster_label;

pub mod logic;

pub struct PollCardData<'a> {
    pub election: &'a Election,
    pub candidate_count: usize,
    pub state: PollState,
    pub tally: &'a Tally,
    pub demo: bool,
    pub index: usize,
}

pub fn render(data: &PollCardData<'_>) -> Html {
    let election = data.election;
    let href = format!("/election/{}", election.slug);
    let heading_id = format!("tally-{}", election.slug);
    let pill = logic::status_class(data.state);
    let label = logic::status_label(data.state, data.demo);
    html! {
        article class={"poll-card" @if data.index == 0 { " poll-card-main" }} {
            div class="poll-card-top" {
                span class="record-number" { (logic::record_number(data.index)) }
                span class=(pill) { span class="status-dot" {} (label) }
            }
            p class="poll-region" {
                (election.region.to_uppercase()) " · ELECTION " (format_calendar_date(&election.election_date).to_uppercase())
            }
            h3 { a href=(href) { (election.title) } }
            p class="poll-card-info" { (logic::candidate_summary(data.candidate_count)) }
            p class="poll-card-meta" {
                "Roster: " (roster_label(election.roster_status)) " · Closes " (format_date_long(election.close_at))
            }
            (tally::render(&TallyView {
                tally: data.tally,
                compact: true,
                demo: data.demo,
                live_refresh: None,
                archived: false,
                share_url: String::new(),
                heading_id,
            }))
            div class="poll-card-footer" {
                a href=(election.source_url) target="_blank" rel="noopener noreferrer" { "INEC source " span aria-hidden="true" { "↗" } }
                a class="poll-card-action" href=(href) { (logic::action_label(data.state)) " " span aria-hidden="true" { "→" } }
            }
        }
    }
}
