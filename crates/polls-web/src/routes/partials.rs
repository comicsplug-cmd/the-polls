use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use maud::Html;
use polls_core::time::now_unix;
use polls_store::tallies;
use serde::Deserialize;

use crate::components::tally::{self, TallyView};
use crate::http::{html_response, internal_error};
use crate::routes::data::{ElectionWithTally, RaceKind, load_all};
use crate::routes::public::{finder_polls, grid_wrapper};
use crate::shared::layout::absolute_url;
use crate::state::WebState;

#[derive(Debug, Deserialize)]
pub struct GridQuery {
    #[serde(default)]
    pub q: Option<String>,
}

pub async fn grid(
    State(state): State<WebState>,
    Path(scope): Path<String>,
    Query(query): Query<GridQuery>,
) -> Response {
    match grid_inner(&state, &scope, query.q.as_deref()).await {
        Ok(html) => html_response(StatusCode::OK, html),
        Err(error) => internal_error(&state, error),
    }
}

async fn grid_inner(
    state: &WebState,
    scope: &str,
    query: Option<&str>,
) -> Result<Html, polls_store::StoreError> {
    let (effective, _now, items) = load_all(&state.app).await?;
    let demo = effective.demo_active();
    match scope {
        "home" | "federal" => {
            let rows: Vec<ElectionWithTally> = items
                .into_iter()
                .filter(|item| item.election.slug.starts_with("president"))
                .collect();
            Ok(grid_wrapper(&rows, demo, true, scope, None))
        }
        "state" => {
            let governorship: Vec<ElectionWithTally> = items
                .into_iter()
                .filter(|item| RaceKind::of(&item.election.slug) == RaceKind::Governorship)
                .collect();
            let finder = finder_polls(&governorship);
            let matched: Vec<String> = match query {
                Some(q) if !q.trim().is_empty() => {
                    crate::components::state_finder::logic::filter(&finder, q)
                        .into_iter()
                        .map(|poll| poll.slug.clone())
                        .collect()
                }
                _ => governorship
                    .iter()
                    .map(|item| item.election.slug.clone())
                    .collect(),
            };
            let rows: Vec<ElectionWithTally> = governorship
                .into_iter()
                .filter(|item| matched.contains(&item.election.slug))
                .collect();
            Ok(grid_wrapper(&rows, demo, false, "state", query))
        }
        _ => Ok(Html::default()),
    }
}

pub async fn tally_fragment(State(state): State<WebState>, Path(slug): Path<String>) -> Response {
    match tally_fragment_inner(&state, &slug).await {
        Ok(Some(html)) => html_response(StatusCode::OK, html),
        Ok(None) => html_response(
            StatusCode::NOT_FOUND,
            maud::html! { p { "Poll not found" } },
        ),
        Err(error) => internal_error(&state, error),
    }
}

async fn tally_fragment_inner(
    state: &WebState,
    slug: &str,
) -> Result<Option<Html>, polls_store::StoreError> {
    let app = &state.app;
    let effective = app.effective_config().await;
    let demo = effective.demo_active();
    let Some(election) = polls_store::elections::get_election_by_slug(&app.db, slug).await? else {
        return Ok(None);
    };
    let tally = tallies::load_tally(&app.db, election.id, &election.title).await?;
    let now = now_unix();
    let _ = now;
    let share_url = absolute_url(&app.config, &format!("/election/{}", election.slug));
    let html = maud::html! {
        div class="tally-board on-dark" {
            (tally::render(&TallyView {
                tally: &tally,
                compact: false,
                demo,
                live_refresh: Some(format!("/partials/tally/{}", election.slug)),
                archived: false,
                share_url,
                heading_id: format!("tally-heading-{}", election.slug),
            }))
        }
    };
    Ok(Some(html))
}
