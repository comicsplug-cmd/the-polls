#[derive(Debug, Clone)]
pub struct FinderPoll {
    pub slug: String,
    pub title: String,
    pub region: String,
    pub is_open: bool,
    pub candidate_count: usize,
}

pub fn state_name(region: &str) -> String {
    region.strip_suffix(" State").unwrap_or(region).to_owned()
}

fn words(value: &str) -> Vec<String> {
    value
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Match a query against a race using word prefixes, not raw substrings:
/// "Rivers" must not match "Cross River State" through "river"+"s".
pub fn matches(poll: &FinderPoll, query: &str) -> bool {
    let terms: Vec<String> = words(query);
    if terms.is_empty() {
        return true;
    }
    let haystack = words(&format!("{} {}", poll.region, poll.title));
    terms
        .iter()
        .all(|term| haystack.iter().any(|word| word.starts_with(term)))
}

pub fn filter<'a>(polls: &'a [FinderPoll], query: &str) -> Vec<&'a FinderPoll> {
    polls.iter().filter(|poll| matches(poll, query)).collect()
}

pub fn build_status(query: &str, match_count: usize, total: usize) -> String {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return format!(
            "{total} governorship races listed. Type part of a state name to narrow the list."
        );
    }
    match match_count {
        0 => format!("No governorship race matches “{trimmed}”."),
        1 => format!("1 match for “{trimmed}”."),
        n => format!("{n} matches for “{trimmed}”."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poll(region: &str, is_open: bool) -> FinderPoll {
        FinderPoll {
            slug: region.to_lowercase().replace(' ', "-"),
            title: format!("{region} Governorship"),
            region: region.into(),
            is_open,
            candidate_count: 10,
        }
    }

    #[test]
    fn rivers_does_not_match_cross_river() {
        let polls = vec![
            poll("Cross River State", false),
            poll("Rivers State", false),
            poll("Lagos State", true),
        ];
        let found = filter(&polls, "Rivers");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].region, "Rivers State");
    }

    #[test]
    fn prefix_typing_matches() {
        let polls = vec![
            poll("Lagos State", true),
            poll("Kano State", false),
            poll("Akwa Ibom State", false),
        ];
        assert_eq!(filter(&polls, "lag").len(), 1);
        assert_eq!(filter(&polls, "akwa ibom").len(), 1);
        assert_eq!(filter(&polls, "  ").len(), 3);
        assert_eq!(filter(&polls, "Atlantis").len(), 0);
    }

    #[test]
    fn strips_state_suffix() {
        assert_eq!(state_name("Cross River State"), "Cross River");
        assert_eq!(state_name("Nigeria"), "Nigeria");
    }

    #[test]
    fn status_messages() {
        assert!(build_status("", 3, 28).contains("28 governorship races"));
        assert_eq!(build_status("Rivers", 1, 28), "1 match for “Rivers”.");
        assert_eq!(
            build_status("River", 0, 28),
            "No governorship race matches “River”."
        );
        assert_eq!(build_status("a", 4, 28), "4 matches for “a”.");
    }
}
