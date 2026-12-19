use maud::{Html, html};
use polls_core::domain::Tally;
use polls_core::tally::{leaders_of, share_percent, sort_tally};

use crate::shared::format::share_text;

pub mod logic;

pub struct TallyView<'a> {
    pub tally: &'a Tally,
    pub compact: bool,
    pub demo: bool,
    pub live_refresh: Option<String>,
    pub archived: bool,
    pub share_url: String,
    pub heading_id: String,
}

pub fn render(view: &TallyView<'_>) -> Html {
    let sorted = sort_tally(&view.tally.results);
    let leaders = leaders_of(&sorted);
    let shown: Vec<_> = if view.compact {
        sorted.iter().take(4).cloned().collect()
    } else {
        sorted.clone()
    };
    let hidden_count = sorted.len().saturating_sub(shown.len());
    let is_empty = view.tally.total_counted <= 0;
    let heading = logic::heading(is_empty, view.compact);
    let eyebrow = logic::eyebrow(is_empty, view.compact);
    let caption = logic::caption(is_empty, view.live_refresh.is_some(), view.archived);

    let watermark_count = if view.compact { 12 } else { 40 };
    let body = html! {
        div class="not-inec-watermark" aria-hidden="true" {
            @for _ in 0..watermark_count {
                span { "NOT INEC" }
            }
        }
        div class="section-heading tally-heading" {
            div {
                p class="eyebrow" { (eyebrow) }
                h2 id=(view.heading_id) { (heading) }
            }
            @if !is_empty {
                p class="count-total" {
                    strong { (view.tally.total_counted) }
                    span { "counted ballots" }
                }
            }
        }
        @if is_empty {
            div class="tally-empty" {
                p class="tally-empty-line" { "No ballots counted yet. " (logic::empty_line(view.compact, view.demo)) }
                @if !shown.is_empty() {
                    ol class="roster-preview" aria-label="Candidate tickets" {
                        @for row in &shown {
                            li {
                                span class="party-tag" { (row.party) }
                                span class="candidate-tally-name" { (row.name) }
                            }
                        }
                    }
                    @if view.compact && hidden_count > 0 {
                        p class="tally-more" { (sorted.len()) " tickets on the ballot" }
                    }
                } @else {
                    p class="empty-note" { "The roster will appear here once it is published." }
                }
            }
        } @else if !shown.is_empty() {
            ol class="tally-list" aria-label="Candidate standings" {
                @for row in &shown {
                    @let share = share_percent(row.total, view.tally.total_counted);
                    @let is_leader = leaders.iter().any(|leader| leader.party == row.party);
                    li class={"tally-row" @if is_leader { " tally-row-leader" }}
                        data-party=(row.party)
                        data-name=(row.name)
                        data-total=(row.total)
                        data-share=(share)
                    {
                        div class="tally-label" {
                            span class="party-tag" { (row.party) }
                            span class="candidate-tally-name" {
                                (row.name)
                                @if is_leader { small class="leader-mark" { "LEADING" } }
                            }
                            strong { (row.total) }
                            @if !view.compact { span class="tally-share" { (share) "%" } }
                        }
                        @let bar_label = format!("{}, {} counted ballots, {} percent{}", row.name, row.total, share, if is_leader { ", currently leading" } else { "" });
                        svg class="tally-bar" viewBox="0 0 100 6" preserveAspectRatio="none" role="img" aria-label=(bar_label) {
                            rect class="tally-bar-fill" x="0" y="0" width=(share) height="6" {}
                        }
                    }
                }
            }
        } @else {
            p class="empty-note" { "The roster will appear here once it is published." }
        }
        @if view.compact && !is_empty && hidden_count > 0 {
            p class="tally-more" { "Showing the top " (shown.len()) " of " (sorted.len()) " tickets" }
        }
        @if !view.compact {
            div class="tally-actions" {
                button type="button" class="button button-outline button-full" data-export-button {
                    span aria-hidden="true" { "⤓" } " Export result image"
                }
                p class="share-note" data-export-note aria-live="polite" { "Downloads a PNG stamped NOT INEC with the method disclaimer." }
                @if !is_empty {
                    @let text = share_text(view.tally, &view.share_url);
                    button type="button" class="button button-outline button-full" data-share data-share-title=(view.tally.election) data-share-text=(text) {
                        span aria-hidden="true" { "↗" } " Share these results"
                    }
                    p class="share-note" data-share-note aria-live="polite" { "Shares the current count with the method disclaimer attached." }
                }
            }
        }
        p class="tally-caption" aria-live="polite" { (caption) }
    };

    let class = if view.compact {
        "tally tally-compact"
    } else {
        "tally"
    };
    let region_label = format!("{} standings", view.tally.election);
    match &view.live_refresh {
        Some(url) => html! {
            section class=(class) aria-label=(region_label) data-tally-poll data-url=(url) data-interval="30000"
                data-export-tally data-export-title=(view.tally.election) data-export-total=(view.tally.total_counted)
                data-export-updated=(view.tally.updated_at.unwrap_or(0)) data-export-url=(view.share_url) {
                (body)
            }
        },
        None => html! {
            section class=(class) aria-label=(region_label)
                data-export-tally data-export-title=(view.tally.election) data-export-total=(view.tally.total_counted)
                data-export-updated=(view.tally.updated_at.unwrap_or(0)) data-export-url=(view.share_url) {
                (body)
            }
        },
    }
}
