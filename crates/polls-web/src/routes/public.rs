use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use maud::{Html, html};
use polls_core::config::DEFAULT_TERMS_VERSION;
use polls_core::domain::{PollState, poll_state};
use polls_core::time::{
    format_calendar_date, format_date_long, format_date_short, format_datetime_wat,
};
use polls_store::ballots;
use serde::Deserialize;

use crate::components::candidate_table;
use crate::components::hero::{self, HeroData};
use crate::components::poll_card::{self, PollCardData};
use crate::components::receipt_view;
use crate::components::state_finder::{self, FinderPoll};
use crate::components::tally::{self, TallyView};
use crate::components::vote_panel::{self, VotePanelData};
use crate::http::{
    api_error, client_key, html_error_with_link, html_rate_limited, html_response, internal_error,
    page_response, redirect,
};
use crate::routes::data::{ElectionWithTally, RaceKind, load_all};
use crate::shared::format::{public_status_label, roster_label};
use crate::shared::layout::{PageMeta, absolute_url, demo_banner};
use crate::state::WebState;

#[derive(Debug, Deserialize)]
pub struct StateQuery {
    #[serde(default)]
    pub q: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct FindQuery {
    #[serde(default, rename = "ref")]
    pub reference: Option<String>,
}

pub fn finder_polls(items: &[ElectionWithTally]) -> Vec<FinderPoll> {
    items
        .iter()
        .map(|item| FinderPoll {
            slug: item.election.slug.clone(),
            title: item.election.title.clone(),
            region: item.election.region.clone(),
            is_open: item.state.is_open(),
            candidate_count: item.tally.results.len(),
        })
        .collect()
}

pub fn poll_cards(items: &[ElectionWithTally], demo: bool) -> Html {
    html! {
        @for (index, item) in items.iter().enumerate() {
            (poll_card::render(&PollCardData {
                election: &item.election,
                candidate_count: item.tally.results.len(),
                state: item.state,
                tally: &item.tally,
                demo,
                index,
            }))
        }
    }
}

fn race_status_note(item: &ElectionWithTally) -> String {
    if item.election.roster_status != polls_core::domain::RosterStatus::Ready {
        roster_label(item.election.roster_status).to_owned()
    } else {
        item.state.label().to_owned()
    }
}

/// Grouped list of races (by state/region) with a client-side filter. Used for
/// the Senate, House of Representatives and State House of Assembly sections.
fn race_directory(
    items: &[ElectionWithTally],
    id: &str,
    search_label: &str,
    open_groups: bool,
) -> Html {
    let mut groups: std::collections::BTreeMap<String, Vec<&ElectionWithTally>> =
        std::collections::BTreeMap::new();
    for item in items {
        groups
            .entry(item.election.region.clone())
            .or_default()
            .push(item);
    }
    let total = items.len();
    html! {
        div class="race-directory" data-race-directory=(id) {
            div class="race-directory-filter" {
                label class="field-label" for=(format!("{id}-search")) { (search_label) }
                input class="input" id=(format!("{id}-search")) type="search" data-race-filter=(id)
                    placeholder="Search state, district or constituency" autocomplete="off";
                p class="muted" data-race-count=(id) {
                    (total) " " @if total == 1 { "race" } @else { "races" }
                    " listed. Open your state to see its ballots."
                }
            }
            @for (region, races) in &groups {
                details class="race-state-group" data-race-group=(region.to_lowercase()) open[open_groups] {
                    summary {
                        span class="race-state-name" { (region) }
                        span class="race-state-count" {
                            (races.len()) " " @if races.len() == 1 { "race" } @else { "races" }
                        }
                    }
                    ul class="race-list" {
                        @for item in races {
                            @let search = format!(
                                "{} {} {}",
                                item.election.title,
                                item.election.region,
                                item.election.slug
                            )
                            .to_lowercase();
                            li class="race-list-item" data-race-row=(search) {
                                a class="race-row" href=(format!("/election/{}", item.election.slug)) {
                                    span class="race-row-main" {
                                        span class="race-row-title" { (item.election.title) }
                                        span class="race-row-meta" {
                                            (item.tally.results.len()) " candidates · " (race_status_note(item))
                                        }
                                    }
                                    span class="race-row-arrow" aria-hidden="true" { "→" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The home page grid wrapper that the browser refreshes every 30 seconds.
pub fn grid_wrapper(
    items: &[ElectionWithTally],
    demo: bool,
    featured: bool,
    scope: &str,
    query: Option<&str>,
) -> Html {
    let mut url = format!("/partials/grid/{scope}");
    if let Some(q) = query.filter(|q| !q.trim().is_empty()) {
        let encoded: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
        url.push_str(&format!("?q={encoded}"));
    }
    let class = if featured {
        "poll-grid poll-grid-featured"
    } else {
        "poll-grid"
    };
    html! {
        div class="grid-live" data-tally-poll data-url=(url) data-interval="30000" {
            div class=(class) {
                (poll_cards(items, demo))
            }
        }
    }
}

pub async fn home(State(state): State<WebState>) -> Response {
    match home_inner(&state).await {
        Ok(response) => response,
        Err(error) => internal_error(&state, error),
    }
}

async fn home_inner(state: &WebState) -> Result<Response, polls_store::StoreError> {
    let app = &state.app;
    let (effective, now, items) = load_all(app).await?;
    let presidential: Vec<&ElectionWithTally> = items
        .iter()
        .filter(|i| i.election.slug.starts_with("president"))
        .collect();
    let governorship: Vec<&ElectionWithTally> = items
        .iter()
        .filter(|i| RaceKind::of(&i.election.slug) == RaceKind::Governorship)
        .collect();
    let senate_count = items
        .iter()
        .filter(|i| RaceKind::of(&i.election.slug) == RaceKind::Senate)
        .count();
    let house_count = items
        .iter()
        .filter(|i| RaceKind::of(&i.election.slug) == RaceKind::House)
        .count();
    let assembly_count = items
        .iter()
        .filter(|i| RaceKind::of(&i.election.slug) == RaceKind::Assembly)
        .count();
    let demo = effective.demo_active();

    let open_items: Vec<&ElectionWithTally> = items.iter().filter(|i| i.state.is_open()).collect();
    let voting_open = !open_items.is_empty();
    let featured = items
        .iter()
        .find(|i| i.election.slug.starts_with("president") && i.state.is_open())
        .or_else(|| open_items.first().copied())
        .or_else(|| items.iter().find(|i| i.election.included))
        .or_else(|| items.first());
    let (featured_href, featured_label) = match featured {
        Some(item) => (
            format!("/election/{}", item.election.slug),
            if item.state.is_open() {
                "Vote now".to_owned()
            } else {
                "View the ballot".to_owned()
            },
        ),
        None => ("#federal".to_owned(), "Choose a poll".to_owned()),
    };
    let earliest_open = items.iter().map(|i| i.election.open_at).min();
    let latest_close = items.iter().map(|i| i.election.close_at).max();
    let closing_label = open_items
        .first()
        .map(|i| format_date_short(i.election.close_at))
        .or_else(|| latest_close.map(format_date_short))
        .unwrap_or_else(|| "—".into());
    let window_eyebrow = if voting_open {
        "POLL WINDOW OPEN"
    } else if latest_close.is_some_and(|close| now > close) {
        "POLL WINDOW CLOSED"
    } else {
        "PLANNED POLL WINDOW"
    };
    let window_line_1 = if voting_open {
        "Now —".to_owned()
    } else {
        earliest_open
            .map(format_date_short)
            .unwrap_or_else(|| "—".into())
    };
    let window_line_2 = if voting_open {
        closing_label.clone()
    } else {
        latest_close
            .map(format_date_short)
            .unwrap_or_else(|| "—".into())
    };
    let note_copy = if voting_open {
        "Voting is open now. The public count updates as verified payments settle."
    } else if latest_close.is_some_and(|close| now > close) {
        "The poll window has closed. Final counts and receipts remain available."
    } else {
        "Ballots open only after roster, payment, legal, and launch checks are complete."
    };

    let presidential_cards: Vec<ElectionWithTally> = presidential
        .iter()
        .map(|item| ElectionWithTally {
            election: item.election.clone(),
            tally: item.tally.clone(),
            state: item.state,
        })
        .collect();
    let governorship_finder = finder_polls(
        &governorship
            .iter()
            .map(|item| ElectionWithTally {
                election: item.election.clone(),
                tally: item.tally.clone(),
                state: item.state,
            })
            .collect::<Vec<_>>(),
    );

    let content = html! {
        (demo_banner(demo))
        (hero::render(&HeroData {
            featured_href: &featured_href,
            featured_label: &featured_label,
            voting_open,
            window_eyebrow,
            window_line_1: &window_line_1,
            window_line_2: &window_line_2,
            note_copy,
            closing_label: &closing_label,
        }))
        @if !presidential_cards.is_empty() {
            section class="page-section wrap" id="federal" {
                div class="section-heading" {
                    div {
                        p class="eyebrow" { "FEDERAL RACES" }
                        h2 { "Federal elections" }
                    }
                    p class="heading-note" {
                        "The national ballot, President first. Every Senate and House of Representatives race has its own INEC-sourced ballot."
                    }
                }
                (grid_wrapper(&presidential_cards, demo, true, "home", None))
                div class="race-group-rows" aria-label="More federal races" {
                    a class="race-group-row" href="/federal#senate" {
                        span { strong { "Senate" } small { "Senatorial district races" } }
                        @if senate_count > 0 {
                            span class="mini-stamp is-open" { (senate_count) " races" }
                        } @else {
                            span class="mini-stamp" { "Roster not published" }
                        }
                        span class="race-group-row-arrow" aria-hidden="true" { "→" }
                    }
                    a class="race-group-row" href="/federal#house" {
                        span { strong { "House of Representatives" } small { "Federal constituency races" } }
                        @if house_count > 0 {
                            span class="mini-stamp is-open" { (house_count) " races" }
                        } @else {
                            span class="mini-stamp" { "Roster not published" }
                        }
                        span class="race-group-row-arrow" aria-hidden="true" { "→" }
                    }
                }
            }
        }
        @if !governorship_finder.is_empty() {
            section class="page-section wrap" id="state" {
                div class="section-heading" {
                    div {
                        p class="eyebrow" { "STATE RACES" }
                        h2 { "Find your state" }
                    }
                    p class="heading-note" {
                        (governorship_finder.len()) " states hold a governorship election in the 2027 cycle. Each ballot lists its own INEC roster, so the candidates differ from state to state."
                    }
                }
                (state_finder::render(&governorship_finder, ""))
                @if assembly_count > 0 {
                    div class="race-group-rows" aria-label="State assembly races" {
                        a class="race-group-row" href="/state#assembly" {
                            span { strong { "State House of Assembly" } small { "State constituency races" } }
                            span class="mini-stamp is-open" { (assembly_count) " races" }
                            span class="race-group-row-arrow" aria-hidden="true" { "→" }
                        }
                    }
                }
            }
        }
        section class="manifesto-wrap" {
            div class="manifesto wrap" {
                p class="eyebrow" { "A NOTE ON THE NUMBERS" }
                p class="manifesto-quote" { "“This is a mock poll." br; em { "It is not the ballot box." } "”" }
                div class="manifesto-bottom" {
                    p {
                        "Paid participation is a signal from a self-selected group. It is not representative by design, and it cannot guarantee one person, one ballot. The method and limits stay visible beside every result."
                    }
                    a class="text-link" href="/method" { "See methodology " span aria-hidden="true" { "↗" } }
                }
            }
        }
        section class="archive-promo wrap" {
            div {
                p class="eyebrow" { "PERMANENT RECORD" }
                h2 { "Every poll stays findable." }
            }
            p { "When a poll closes, its final result and methodology move into the archive. The public record remains available after ballot details are detached." }
            a class="button button-outline" href="/archive" { "Visit the archive " span aria-hidden="true" { "→" } }
        }
    };
    let meta = PageMeta::new(
        "The Polls — Nigerian Mock Poll 2027",
        "Independent Nigerian paid mock poll for the 2027 presidential, governorship, Senate, House of Representatives and State House of Assembly elections. Follow live mock-poll counts and receipts. Not INEC, not an official election.",
        "/",
    );
    Ok(page_response(state, StatusCode::OK, &meta, content))
}

pub async fn federal(State(state): State<WebState>) -> Response {
    match federal_inner(&state).await {
        Ok(response) => response,
        Err(error) => internal_error(&state, error),
    }
}

async fn federal_inner(state: &WebState) -> Result<Response, polls_store::StoreError> {
    let (effective, _now, items) = load_all(&state.app).await?;
    let demo = effective.demo_active();
    let mut presidential: Vec<ElectionWithTally> = Vec::new();
    let mut senate: Vec<ElectionWithTally> = Vec::new();
    let mut house: Vec<ElectionWithTally> = Vec::new();
    for item in items {
        match RaceKind::of(&item.election.slug) {
            RaceKind::President => presidential.push(item),
            RaceKind::Senate => senate.push(item),
            RaceKind::House => house.push(item),
            _ => {}
        }
    }
    let candidate_count = presidential
        .first()
        .map(|item| item.tally.results.len())
        .unwrap_or(0);
    let senate_count = senate.len();
    let house_count = house.len();
    let content = html! {
        (demo_banner(demo))
        section class="election-mast wrap" {
            a class="back-link" href="/" { "← All polls" }
            p class="eyebrow" { "FEDERAL RACES · NATIONAL" }
            h1 { "Federal elections" }
            p class="election-subtitle" {
                "The national ballot: President, Senate and House of Representatives. Every listed race has its own INEC-sourced roster and its own ballot."
            }
        }
        @if !presidential.is_empty() {
            section class="page-section wrap" id="president" {
                div class="section-heading" {
                    div {
                        p class="eyebrow" { "ONE NATIONAL RACE" }
                        h2 { "President" }
                    }
                    p class="heading-note" {
                        "The single national contest. Open the ballot to review all " (candidate_count) " candidate tickets, make a selection, and follow the count."
                    }
                }
                (grid_wrapper(&presidential, demo, true, "federal", None))
            }
        }
        section class="page-section wrap race-group-section" id="senate" {
            div class="section-heading" {
                div {
                    p class="eyebrow" { "FEDERAL · SENATE" }
                    h2 { "Senate" }
                }
                @if senate_count > 0 {
                    p class="heading-note" {
                        (senate_count) " senatorial district races, grouped by state. Each ballot lists its own candidates."
                    }
                }
            }
            @if senate_count > 0 {
                (race_directory(&senate, "senate", "Find your senatorial district", false))
            } @else {
                article class="race-group-card" {
                    div class="race-group-card-top" {
                        span class="record-number" { "FEDERAL · SENATE" }
                        span class="status-pill" { span class="status-dot" {} "Roster not published" }
                    }
                    h3 { "Senate races are not on the ballot yet" }
                    p { "Senatorial district races will be listed here once their rosters are published and checked." }
                }
            }
        }
        section class="page-section wrap race-group-section" id="house" {
            div class="section-heading" {
                div {
                    p class="eyebrow" { "FEDERAL · HOUSE OF REPRESENTATIVES" }
                    h2 { "House of Representatives" }
                }
                @if house_count > 0 {
                    p class="heading-note" {
                        (house_count) " federal constituency races, grouped by state. Each ballot lists its own candidates."
                    }
                }
            }
            @if house_count > 0 {
                (race_directory(&house, "house", "Find your federal constituency", false))
            } @else {
                article class="race-group-card" {
                    div class="race-group-card-top" {
                        span class="record-number" { "FEDERAL · HOUSE OF REPRESENTATIVES" }
                        span class="status-pill" { span class="status-dot" {} "Roster not published" }
                    }
                    h3 { "House races are not on the ballot yet" }
                    p { "Federal constituency races will be listed here once their rosters are published and checked." }
                }
            }
        }
    };
    let meta = PageMeta::new(
        "Federal mock polls 2027",
        "Federal races in this independent mock poll: President, Senate and House of Representatives. Not INEC and not official elections.",
        "/federal",
    );
    Ok(page_response(state, StatusCode::OK, &meta, content))
}

pub async fn state_page(
    State(state): State<WebState>,
    Query(query): Query<StateQuery>,
) -> Response {
    match state_inner(&state, query).await {
        Ok(response) => response,
        Err(error) => internal_error(&state, error),
    }
}

async fn state_inner(
    state: &WebState,
    query: StateQuery,
) -> Result<Response, polls_store::StoreError> {
    let (effective, _now, items) = load_all(&state.app).await?;
    let demo = effective.demo_active();
    let mut governorship: Vec<ElectionWithTally> = Vec::new();
    let mut assembly: Vec<ElectionWithTally> = Vec::new();
    for item in items {
        match RaceKind::of(&item.election.slug) {
            RaceKind::Governorship => governorship.push(item),
            RaceKind::Assembly => assembly.push(item),
            _ => {}
        }
    }
    let finder = finder_polls(&governorship);
    let q = query.q.unwrap_or_default();
    let governorship_count = governorship.len();
    let assembly_count = assembly.len();
    let matched_slugs: Vec<String> = state_finder::logic::filter(&finder, &q)
        .into_iter()
        .map(|poll| poll.slug.clone())
        .collect();
    let filtered: Vec<ElectionWithTally> = governorship
        .into_iter()
        .filter(|item| matched_slugs.contains(&item.election.slug))
        .collect();
    let assembly_query = q.trim().to_lowercase();
    let assembly_filtered: Vec<ElectionWithTally> = if assembly_query.is_empty() {
        assembly
    } else {
        assembly
            .into_iter()
            .filter(|item| {
                format!("{} {}", item.election.region, item.election.title)
                    .to_lowercase()
                    .contains(&assembly_query)
            })
            .collect()
    };
    let assembly_shown = assembly_filtered.len();
    let content = html! {
        (demo_banner(demo))
        section class="election-mast wrap" {
            a class="back-link" href="/#state" { "← Find your state" }
            p class="eyebrow" { "STATE RACES" }
            h1 { "State elections" }
            p class="election-subtitle" {
                "Governorship and State House of Assembly races state by state. Each ballot lists its own INEC roster, so the candidates differ from state to state."
            }
        }
        section class="page-section wrap" id="governorship-races" {
            div class="section-heading" {
                div {
                    p class="eyebrow" { "STATE BY STATE" }
                    h2 { "Governorship" }
                }
                p class="heading-note" { (governorship_count) " states hold a governorship election in the 2027 cycle." }
            }
            (state_finder::render(&finder, &q))
            @if filtered.is_empty() {
                p class="empty-note" {
                    "No governorship race matches that search. " a class="text-link" href="/state" { "Clear the search" }
                }
            } @else {
                (grid_wrapper(&filtered, demo, false, "state", Some(&q)))
            }
        }
        section class="page-section wrap race-group-section" id="assembly" {
            div class="section-heading" {
                div {
                    p class="eyebrow" { "STATE · STATE HOUSE OF ASSEMBLY" }
                    h2 { "State House of Assembly" }
                }
                @if assembly_count > 0 {
                    p class="heading-note" {
                        (assembly_count) " state constituency races, grouped by state. Each ballot lists its own candidates."
                    }
                }
            }
            @if assembly_count > 0 {
                @if !assembly_query.is_empty() {
                    p class="muted" {
                        "Showing " (assembly_shown) " of " (assembly_count) " state assembly races matching “" (q.trim()) "”. "
                        a class="text-link" href="/state#assembly" { "Show all" }
                    }
                }
                (race_directory(&assembly_filtered, "assembly", "Find your state constituency", !assembly_query.is_empty()))
            } @else {
                article class="race-group-card" {
                    div class="race-group-card-top" {
                        span class="record-number" { "STATE · STATE HOUSE OF ASSEMBLY" }
                        span class="status-pill" { span class="status-dot" {} "Roster not published" }
                    }
                    h3 { "State assembly races are not on the ballot yet" }
                    p { "State assembly races will be listed here once their rosters are published and checked." }
                }
            }
            p class="source-note" {
                "Anambra, Bayelsa, Edo, Ekiti, Imo, Kogi, Ondo and Osun hold off-cycle governorship elections and are not part of the 2027 general election. National Assembly races (Senate and House of Representatives) are grouped under Federal elections."
            }
        }
    };
    let meta = PageMeta::new(
        "State mock polls 2027",
        "State races in this independent mock poll: governorship races state by state and State House of Assembly constituencies. Not INEC and not official elections.",
        "/state",
    );
    Ok(page_response(state, StatusCode::OK, &meta, content))
}

/// Render the full election detail page with an explicit status code (also
/// used by POST /vote on error).
pub async fn render_election_with_status(
    state: &WebState,
    slug: &str,
    error: Option<&str>,
    status: StatusCode,
) -> Result<Response, polls_store::StoreError> {
    let app = &state.app;
    let effective = app.effective_config().await;
    let now = polls_core::time::now_unix();
    let Some(election) = polls_store::elections::get_election_by_slug(&app.db, slug).await? else {
        return Ok(html_error_with_link(
            state,
            StatusCode::NOT_FOUND,
            "That record is not here.",
            "The poll may have been renamed, or the link may be incomplete. Nothing about an existing ballot or receipt has changed.",
            "/",
            "All polls",
        ));
    };
    let candidates = polls_store::elections::list_candidates(&app.db, election.id).await?;
    let tally = polls_store::tallies::load_tally(&app.db, election.id, &election.title).await?;
    let poll_state = poll_state(&election, &effective, now);
    let demo = effective.demo_active();
    let closed_like = matches!(poll_state, PollState::Closed | PollState::ForceClosed);
    let pill_class = match poll_state {
        PollState::Open => "status-pill status-open",
        PollState::Closed | PollState::ForceClosed | PollState::Excluded => {
            "status-pill status-closed"
        }
        PollState::RosterPending => "status-pill status-bad",
        _ => "status-pill",
    };
    let pill_label = if poll_state == PollState::Open && demo {
        "TEST MODE · VOTING OPEN"
    } else {
        poll_state.label()
    };
    let countdown_text = if demo {
        "TEST WINDOW · NO REAL MONEY".to_owned()
    } else if poll_state == PollState::Open && now <= election.close_at {
        format!("Closes {}", format_datetime_wat(election.close_at))
    } else if now < election.open_at {
        format!("Opens {}", format_date_long(election.open_at))
    } else {
        "Poll closed".to_owned()
    };
    let ballot_copy = if poll_state == PollState::Open {
        if demo {
            "Review the list, select one candidate, then continue with a Paystack test payment."
        } else {
            "Review the list, select one candidate, then continue to secure payment."
        }
    } else if closed_like {
        "This poll is closed. The final standings and candidate record remain available."
    } else {
        "Review the candidate list. Voting opens only when the poll window and launch checks are complete."
    };
    let share_url = absolute_url(&app.config, &format!("/election/{}", election.slug));
    let tally_fragment = format!("/partials/tally/{}", election.slug);

    let content = html! {
        (demo_banner(demo))
        section class="election-mast wrap" {
            a class="back-link" href="/" { "← All polls" }
            p class="eyebrow" { "MOCK POLL · " (election.region.to_uppercase()) }
            div class="election-title-row" {
                div {
                    h1 { (election.title) }
                    p class="election-subtitle" {
                        "Election scheduled for " (format_calendar_date(&election.election_date))
                        " · Poll closes " (format_date_long(election.close_at))
                    }
                }
                span class=(pill_class) { span class="status-dot" {} (pill_label) }
            }
            div class="election-meta" {
                div {
                    span { "Poll clock" }
                    strong {
                        span class="countdown" data-countdown data-open=(election.open_at) data-close=(election.close_at) data-is-open=(if poll_state.is_open() { "true" } else { "false" }) data-server-now=(now) data-demo=(if demo { "true" } else { "false" }) { (countdown_text) }
                    }
                    small { @if demo { "Schedule gates bypassed in test mode" } @else { "Server-authoritative deadline" } }
                }
                div {
                    span { "Poll window" }
                    strong { (format_date_long(election.open_at)) " — " (format_date_long(election.close_at)) }
                    small { @if !demo && effective.open_polls_now { "Opened early · scheduled window shown" } @else { "Closes 23:59:59 West Africa Time" } }
                }
                div {
                    span { "Candidate tickets" }
                    strong { @if candidates.is_empty() { "Roster unpublished" } @else { (candidates.len()) " tickets listed" } }
                    small { (roster_label(election.roster_status)) " · names follow the linked INEC source" }
                }
                div {
                    span { "Official source" }
                    a href=(election.source_url) target="_blank" rel="noopener noreferrer" { (election.source_label) " ↗" }
                }
            }
        }
        div class="election-layout wrap" {
            section class="ballot-stage" aria-labelledby="ballot-heading" {
                div class="ballot-stage-heading" {
                    p class="eyebrow" { "YOUR BALLOT" }
                    h2 id="ballot-heading" { "Choose one ticket" }
                    p { (ballot_copy) }
                }
                ol class="ballot-steps" aria-label="Voting steps" {
                    li aria-current="step" { span { "1" } "Choose a ticket" }
                    li { span { "2" } "Pay securely" }
                    li { span { "3" } "Track your receipt" }
                }
                (vote_panel::render(&VotePanelData {
                    election: &election,
                    candidates: &candidates,
                    state: poll_state,
                    demo,
                    terms_version: DEFAULT_TERMS_VERSION,
                    error,
                }))
                div class="small-print" {
                    p class="eyebrow" { "BEFORE YOU TAKE PART" }
                    p { "A ₦100 base ballot price applies. Paystack’s fee is added at checkout. No voter name, phone, NIN, or account number is collected." }
                    a class="text-link" href="/privacy" { "Read privacy details →" }
                }
            }
            aside class="standings-column" aria-label=(format!("{} standings", election.title)) {
                div class="tally-board on-dark" {
                    (tally::render(&TallyView {
                        tally: &tally,
                        compact: false,
                        demo,
                        live_refresh: Some(tally_fragment),
                        archived: false,
                        share_url: share_url.clone(),
                        heading_id: format!("tally-heading-{}", election.slug),
                    }))
                }
                div class="standings-note" {
                    p class="eyebrow" { "HOW TO READ THIS" }
                    p { "Standings include successfully verified ballots only. A tie is shown when candidates share the top count." }
                    a class="text-link" href="/method" { "Read the counting method →" }
                }
            }
        }
        section class="candidate-record wrap" aria-labelledby="candidate-heading" {
            div class="section-heading" {
                div {
                    p class="eyebrow" { "THE SOURCE RECORD" }
                    h2 id="candidate-heading" { "Candidate roster" }
                }
                span class="record-count" { (candidates.len()) " RECORDS" }
            }
            (candidate_table::render(&candidates, &election.source_url, &election.source_label))
        }
    };
    let title = format!("{} mock poll", election.title);
    let description = format!(
        "{}: review the candidate tickets, cast a mock ballot, and follow the public count. Independent mock poll, not INEC.",
        election.title
    );
    let canonical = format!("/election/{}", election.slug);
    let meta = PageMeta::new(&title, &description, &canonical);
    Ok(page_response(state, status, &meta, content))
}

/// Render the full election detail page (200 OK).
pub async fn render_election_page(
    state: &WebState,
    slug: &str,
    error: Option<&str>,
) -> Result<Response, polls_store::StoreError> {
    render_election_with_status(state, slug, error, StatusCode::OK).await
}

pub async fn election(State(state): State<WebState>, Path(slug): Path<String>) -> Response {
    match render_election_page(&state, &slug, None).await {
        Ok(response) => response,
        Err(error) => internal_error(&state, error),
    }
}

pub async fn find(State(state): State<WebState>, Query(query): Query<FindQuery>) -> Response {
    let mut error: Option<String> = None;
    let mut value = String::new();
    if let Some(reference) = &query.reference {
        value = reference.clone();
        match polls_core::normalize_public_ref(reference) {
            Some(normalized) => return redirect(&format!("/receipt/{normalized}")),
            None => {
                error = Some(
                    "Enter a receipt ID starting pr_, or a ballot code like TP26-1A2B3C4D-5E6F7A8B.".into(),
                );
            }
        }
    }
    let content = html! {
        section class="receipt-page" {
            p class="eyebrow" { "BALLOT LOOKUP" }
            h1 { "Find your ballot." }
            p class="receipt-copy" {
                "Enter the receipt ID from checkout, or the ballot code created when Paystack confirmed your payment. The page shows whether the ballot counted, never who it was for."
            }
            form class="find-form" action="/find" method="get" {
                label class="field-label" for="receipt-lookup" { "Receipt ID or ballot code" }
                div class="find-row" {
                    input class="input" id="receipt-lookup" name="ref" value=(value) placeholder="TP26-1A2B3C4D-5E6F7A8B" autocomplete="off" spellcheck="false" required;
                    button type="submit" class="button button-dark" { "Find ballot" }
                }
                @if let Some(message) = &error {
                    p class="form-error" role="alert" { (message) }
                }
                p class="muted" { "Both identifiers are candidate-blind. A ballot code is created only after Paystack confirms a successful payment." }
            }
            p class="receipt-privacy" {
                "Lost both identifiers? We cannot recover them from a name, phone number, card, or bank account, because none of those are stored."
            }
            a class="text-link" href="/" { "← Back to The Polls" }
        }
    };
    let meta = PageMeta::new(
        "Find your ballot",
        "Look up a candidate-blind mock-poll receipt by receipt ID or ballot code.",
        "/find",
    )
    .noindex();
    page_response(&state, StatusCode::OK, &meta, content)
}

fn receipt_rate_limit(
    state: &WebState,
    headers: &HeaderMap,
    peer: Option<std::net::SocketAddr>,
) -> Option<Response> {
    let key = client_key(headers, peer, state.app.config.trusted_proxy_hops);
    if let Err(limited) = state
        .limits
        .check(polls_core::ratelimit::Namespace::ReceiptLookup, &key)
    {
        polls_service::metrics::Metrics::inc(&state.app.metrics.rate_limited);
        return Some(html_rate_limited(state, limited.retry_after));
    }
    None
}

pub async fn receipt(
    State(state): State<WebState>,
    Path(receipt_id): Path<String>,
    headers: HeaderMap,
    peer: crate::http::PeerAddr,
) -> Response {
    if let Some(response) = receipt_rate_limit(&state, &headers, peer.0) {
        return response;
    }
    let Some(lookup) = polls_core::normalize_public_ref(&receipt_id) else {
        return html_error_with_link(
            &state,
            StatusCode::BAD_REQUEST,
            "That code does not look right.",
            "A receipt ID starts with pr_ followed by 32 hexadecimal characters. A ballot code looks like TP26-1A2B3C4D-5E6F7A8B, and is created only after Paystack confirms a payment.",
            "/find",
            "Try another code",
        );
    };
    match ballots::find_receipt(&state.app.db, &lookup).await {
        Ok(Some(receipt)) => {
            let content =
                html! { section class="receipt-page" { (receipt_view::render(&receipt)) } };
            let meta = PageMeta::new(
                "Receipt",
                "Candidate-blind receipt status for The Polls.",
                "/receipt",
            )
            .noindex();
            page_response(&state, StatusCode::OK, &meta, content)
        }
        Ok(None) => html_error_with_link(
            &state,
            StatusCode::NOT_FOUND,
            "We could not find this receipt.",
            "No ballot matches that identifier. If you paid by transfer, the receipt is ready as soon as checkout creates it — check the link you were shown before paying.",
            "/find",
            "Try another code",
        ),
        Err(error) => internal_error(&state, error),
    }
}

pub async fn receipt_fragment(
    State(state): State<WebState>,
    Path(receipt_id): Path<String>,
) -> Response {
    let Some(lookup) = polls_core::normalize_public_ref(&receipt_id) else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_receipt",
            "Receipt ID not recognised",
        );
    };
    match ballots::find_receipt(&state.app.db, &lookup).await {
        Ok(Some(receipt)) => html_response(StatusCode::OK, receipt_view::render(&receipt)),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "not_found", "Receipt not found"),
        Err(error) => internal_error(&state, error),
    }
}

pub async fn method(State(state): State<WebState>) -> Response {
    let config = &state.app.config;
    let content = html! {
        article class="document-page" {
            p class="eyebrow" { "THE PUBLIC METHOD · VERSION 1.0" }
            h1 { "What the count can tell you." }
            p class="document-lead" {
                "The Polls is an independent, paid mock poll. It records the choices of people who choose to participate. It is not an official election, a probability sample, or a forecast."
            }
            div class="document-meta" {
                span { "Published 18 December 2026" }
                span { "Applies to the 2027 mock-poll window" }
                span { "Terms version " (DEFAULT_TERMS_VERSION) }
            }
            section {
                h2 { "Who may take part" }
                p { "Anyone with access to an accepted Paystack payment method may submit a ballot while a listed poll is open. Participation is voluntary and self-selected. The results should not be read as representative of Nigeria or any state." }
            }
            section {
                h2 { "What makes a ballot count" }
                p { "Paystack confirms each payment on the server. A ballot counts only for a successful NGN transaction matching the configured ₦100 base price and completed by the poll cutoff. The payment completion time reported by Paystack is the cutoff authority, so an on-time payment can count even if its webhook arrives later." }
                p { "We use a card authorization signature to block a second ballot in the same election when Paystack supplies one. For transfers and cards without a signature, an election-scoped HMAC device fingerprint may flag abuse. These measures do not prove a person’s identity and " strong { "cannot guarantee one person, one ballot." } }
            }
            section {
                h2 { "Payment and refunds" }
                p { "The ballot base price is ₦100. Paystack’s fee is added to the customer’s total and shown before payment. A successful payment that is late, duplicated, mismatched, or otherwise unable to count is submitted for a full refund of the amount paid. A payment above the required total still counts once; the surplus is recorded against the receipt and can be refunded on request through support or the operator console. Paystack processes the refund; the original processing fee is not returned. A refund is described as complete only after Paystack reports it processed." }
            }
            section {
                h2 { "Candidate records" }
                p { "Candidate names and party affiliations are taken from the linked official INEC lists. A governorship poll is included only after its official list and internal roster QA are complete. Candidate lists can change; source links and roster status stay visible." }
            }
            section {
                h2 { "Live tallies and archive" }
                p { "Results update after verified settlement. We publish counted ballot totals, not payment attempts. After the poll closes, the result remains in a permanent archive. Sixty days after close, candidate and location links are detached from individual ballot records while aggregate results remain." }
            }
            section {
                h2 { "What this poll does not claim" }
                p { "We do not claim the result predicts an official election, reflects a representative sample, or measures the views of all Nigerians. The poll does not award prizes, calculate odds, or claim accuracy." }
            }
            p class="document-endnote" {
                "Questions about the method can be sent to " a href=(format!("mailto:{}", config.support_email)) { (config.support_email) } ". Operated by " (config.operator_name) "."
            }
        }
    };
    let meta = PageMeta::new(
        "Methodology",
        "How The Polls verifies payments, counts ballots, and describes the limits of a paid mock poll.",
        "/method",
    );
    page_response(&state, StatusCode::OK, &meta, content)
}

pub async fn privacy(State(state): State<WebState>) -> Response {
    let config = &state.app.config;
    let content = html! {
        article class="document-page" {
            p class="eyebrow" { "PRIVACY · VERSION 1.0" }
            h1 { "Less data, for less time." }
            p class="document-lead" {
                "The Polls does not ask for a voter’s name, phone number, NIN, or bank account. Payment processing happens through Paystack. Data linked to a ballot is treated as sensitive until it is detached or purged."
            }
            div class="document-meta" {
                span { "Published 18 December 2026" }
                span { "Data controller: " (config.operator_name) }
            }
            section {
                h2 { "Data we keep" }
                p { "We keep a random receipt identifier, the selected poll and candidate, optional state or country selection, ballot status, payment base amount, actual amount paid, provider fee, payment reference, and limited fraud-prevention fingerprints. We record acceptance of the current terms. We send Paystack a synthetic email address made from a random payment reference; we do not send candidate choice or location in payment metadata." }
            }
            section {
                h2 { "Payment provider" }
                p { "Paystack processes the payment and may collect information required by its payment methods. The Polls does not receive or store card numbers, bank credentials, account numbers, or payer contact details from that checkout." }
            }
            section {
                h2 { "Retention schedule" }
                ul {
                    li { "Candidate and optional location links are kept through poll close plus 60 days, then detached from individual ballot records." }
                    li { "Minimal payment-to-receipt support references are kept for up to one year after poll close to resolve refunds and disputes." }
                    li { "At one year, payment references, provider transaction IDs, card and device hashes, webhook event keys, and terms-acceptance timestamps are purged. Receipt status and aggregate results remain." }
                }
            }
            section {
                h2 { "Receipt privacy" }
                p { "A receipt page shows the poll, status, and time only. It never shows the candidate selected or payment identifiers. Its title and share metadata are also candidate-blind." }
            }
            section {
                h2 { "Security" }
                p { "Payment events are verified against the raw webhook body and deduplicated. Raw webhook payloads and payer details are not stored. The restricted admin console uses password hashing, secure session cookies, CSRF checks, and an audit trail. Production backups must be encrypted and access-controlled." }
            }
            section {
                h2 { "Contact" }
                p { "This notice is published by " (config.operator_name) ". Data questions and deletion requests can be sent to " a href=(format!("mailto:{}", config.support_email)) { (config.support_email) } "." }
            }
        }
    };
    let meta = PageMeta::new(
        "Privacy",
        "What The Polls collects, why it is linked, and when it is detached or deleted.",
        "/privacy",
    );
    page_response(&state, StatusCode::OK, &meta, content)
}

pub async fn terms(State(state): State<WebState>) -> Response {
    let config = &state.app.config;
    let content = html! {
        article class="document-page" {
            p class="eyebrow" { "TERMS · VERSION " (DEFAULT_TERMS_VERSION) }
            h1 { "Taking part in a mock poll." }
            p class="document-lead" {
                "By submitting a ballot, you agree to these terms. Version " (DEFAULT_TERMS_VERSION) " is the current published version and applies to every paid ballot."
            }
            div class="document-meta" {
                span { "Version " (DEFAULT_TERMS_VERSION) }
                span { "Poll window · 26 December 2026 – 4 January 2027 WAT" }
                span { "Operator · " (config.operator_name) }
            }
            section {
                h2 { "Nature of the service" }
                p { "The Polls runs independent paid mock polls. It is not operated by INEC and is not an official election, scientific poll, or prediction. No prizes, odds, or accuracy claims are offered." }
            }
            section {
                h2 { "Price and payment" }
                p { "The base price for one ballot in one election is ₦100. Paystack adds its processing fee to your total. The final total is shown before you authorize payment. Each election is a separate ballot. You must not use the service to disrupt the poll or submit automated transactions. If you pay more than the total shown, one ballot still counts and the surplus is recorded against your receipt; contact support with the receipt ID and it will be refunded. Paying less than the total shown does not count, and the payment is refunded in full." }
            }
            section {
                h2 { "Counting and refunds" }
                p { "A ballot counts after the server verifies a successful NGN payment and confirms that Paystack completed it by the election cutoff. A successful payment that cannot count will be submitted to Paystack for a full refund of the amount actually paid. Paystack processes refunds; processing fees are not returned. A refund is complete only after Paystack confirms its processed status." }
            }
            section {
                h2 { "Limits" }
                p { "We use card signatures where provided and soft abuse signals in other cases, but cannot guarantee one person, one ballot. Results reflect participants, not all voters. Polls may be moved as a whole if launch gates are missed; any new dates will be published before payment opens." }
            }
            section {
                h2 { "Privacy and contact" }
                p {
                    "See the " a href="/privacy" { "privacy notice" } " for collection, retention, and deletion details. This service is operated by "
                    (config.operator_name) ". Questions and support requests: " a href=(format!("mailto:{}", config.support_email)) { (config.support_email) } "."
                }
            }
        }
    };
    let meta = PageMeta::new(
        "Terms",
        "Terms for taking part in The Polls mock poll.",
        "/terms",
    );
    page_response(&state, StatusCode::OK, &meta, content)
}

pub async fn archive(State(state): State<WebState>) -> Response {
    match archive_inner(&state).await {
        Ok(response) => response,
        Err(error) => internal_error(&state, error),
    }
}

async fn archive_inner(state: &WebState) -> Result<Response, polls_store::StoreError> {
    let app = &state.app;
    let (_effective, now, items) = load_all(app).await?;
    let closed: Vec<&ElectionWithTally> = items
        .iter()
        .filter(|item| {
            matches!(item.state, PollState::Closed | PollState::ForceClosed)
                || now > item.election.close_at
        })
        .collect();
    let content = html! {
        section class="archive-page" {
            p class="eyebrow" { "THE PERMANENT RECORD" }
            h1 { "Poll archive" }
            p class="document-lead" {
                "Closed polls, final tallies, and the methodology that applied at the time stay available here."
            }
            @if closed.is_empty() {
                div class="archive-empty" {
                    p class="eyebrow" { "UPCOMING · NOT YET CLOSED" }
                    h2 { "No closed poll yet" }
                    p class="muted" {
                        "The archive will hold the final result once a poll closes. Results remain live while the poll is open. "
                        a class="text-link" href="/method" { "Read the current method →" }
                    }
                }
            } @else {
                @for item in &closed {
                    article class="archive-entry" {
                        h2 { a href=(format!("/election/{}", item.election.slug)) { (item.election.title) } }
                        p class="archive-meta" {
                            (item.election.region.to_uppercase()) " · CLOSED " (format_date_long(item.election.close_at).to_uppercase()) " · " (public_status_label(polls_core::PublicStatus::Counted).to_uppercase()) " BALLOTS: " (item.tally.total_counted)
                        }
                        (tally::render(&TallyView {
                            tally: &item.tally,
                            compact: false,
                            demo: false,
                            live_refresh: None,
                            archived: true,
                            share_url: absolute_url(&app.config, &format!("/election/{}", item.election.slug)),
                            heading_id: format!("archive-tally-{}", item.election.slug),
                        }))
                    }
                }
            }
            p class="muted archive-note" {
                "The archive is permanent. Individual candidate and location links are detached after poll close plus 60 days; the aggregate record remains."
            }
        }
    };
    let meta = PageMeta::new(
        "Poll archive",
        "Permanent archive of The Polls results and methodologies.",
        "/archive",
    );
    Ok(page_response(state, StatusCode::OK, &meta, content))
}
