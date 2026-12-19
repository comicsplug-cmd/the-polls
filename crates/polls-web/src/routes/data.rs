use std::collections::HashMap;

use polls_core::config::Config;
use polls_core::domain::{Election, PollState, Tally, poll_state};
use polls_core::time::now_unix;
use polls_service::App;
use polls_store::{StoreError, elections, tallies};

/// Which family of race a poll belongs to, derived from its slug.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RaceKind {
    President,
    Governorship,
    Senate,
    House,
    Assembly,
    Other,
}

impl RaceKind {
    pub fn of(slug: &str) -> Self {
        if slug.starts_with("president") {
            Self::President
        } else if slug.contains("-governor-") {
            Self::Governorship
        } else if slug.starts_with("senate-") {
            Self::Senate
        } else if slug.starts_with("house-") {
            Self::House
        } else if slug.starts_with("assembly-") {
            Self::Assembly
        } else {
            Self::Other
        }
    }

    /// Key used by the admin console filter.
    pub fn key(self) -> &'static str {
        match self {
            Self::President => "president",
            Self::Governorship => "governor",
            Self::Senate => "senate",
            Self::House => "house",
            Self::Assembly => "assembly",
            Self::Other => "other",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "president" => Some(Self::President),
            "governor" => Some(Self::Governorship),
            "senate" => Some(Self::Senate),
            "house" => Some(Self::House),
            "assembly" => Some(Self::Assembly),
            "other" => Some(Self::Other),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::President => "President",
            Self::Governorship => "Governorship",
            Self::Senate => "Senate",
            Self::House => "House of Representatives",
            Self::Assembly => "State House of Assembly",
            Self::Other => "Other",
        }
    }
}

pub struct ElectionWithTally {
    pub election: Election,
    pub tally: Tally,
    pub state: PollState,
}

pub fn empty_tally(election: &Election) -> Tally {
    Tally {
        election: election.title.clone(),
        total_counted: 0,
        updated_at: None,
        results: Vec::new(),
    }
}

pub async fn load_all(app: &App) -> Result<(Config, i64, Vec<ElectionWithTally>), StoreError> {
    let effective = app.effective_config().await;
    let now = now_unix();
    let rows = elections::list_elections(&app.db).await?;
    let tally_rows: HashMap<String, Tally> =
        tallies::list_tallies(&app.db).await?.into_iter().collect();
    let items = rows
        .into_iter()
        .map(|election| {
            let state = poll_state(&election, &effective, now);
            let tally = tally_rows
                .get(&election.slug)
                .cloned()
                .unwrap_or_else(|| empty_tally(&election));
            ElectionWithTally {
                election,
                tally,
                state,
            }
        })
        .collect();
    Ok((effective, now, items))
}
