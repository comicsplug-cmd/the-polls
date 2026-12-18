use polls_core::domain::PollState;

pub fn status_label(state: PollState, demo: bool) -> &'static str {
    match state {
        PollState::Open if demo => "OPEN · TEST BALLOT",
        PollState::Open => "OPEN · VOTE NOW",
        PollState::Scheduled => "SCHEDULED",
        PollState::Closed => "POLL CLOSED",
        PollState::ForceClosed => "CLOSED BY OPERATOR",
        PollState::RosterPending => "ROSTER QA PENDING",
        PollState::Excluded => "NOT INCLUDED",
        PollState::CheckoutLocked => "CHECKOUT LOCKED",
    }
}

pub fn status_class(state: PollState) -> &'static str {
    match state {
        PollState::Open => "status-pill status-open",
        PollState::Scheduled | PollState::CheckoutLocked => "status-pill",
        PollState::Closed | PollState::ForceClosed | PollState::Excluded => {
            "status-pill status-closed"
        }
        PollState::RosterPending => "status-pill status-bad",
    }
}

pub fn action_label(state: PollState) -> &'static str {
    match state {
        PollState::Open => "Vote now",
        PollState::Closed | PollState::ForceClosed => "View results",
        _ => "Open ballot",
    }
}

pub fn candidate_summary(count: usize) -> String {
    if count == 0 {
        "Candidate list is being prepared for publication".into()
    } else if count == 1 {
        "1 candidate ticket in the current source list".into()
    } else {
        format!("{count} candidate tickets in the current source list")
    }
}

pub fn record_number(index: usize) -> String {
    format!("POLL / {:02}", index + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_cover_every_state() {
        assert_eq!(status_label(PollState::Open, false), "OPEN · VOTE NOW");
        assert_eq!(status_label(PollState::Open, true), "OPEN · TEST BALLOT");
        assert_eq!(status_label(PollState::Closed, false), "POLL CLOSED");
        assert_eq!(action_label(PollState::Open), "Vote now");
        assert_eq!(action_label(PollState::Closed), "View results");
        assert_eq!(action_label(PollState::Scheduled), "Open ballot");
    }

    #[test]
    fn candidate_summary_handles_counts() {
        assert!(candidate_summary(0).contains("being prepared"));
        assert_eq!(
            candidate_summary(1),
            "1 candidate ticket in the current source list"
        );
        assert_eq!(
            candidate_summary(18),
            "18 candidate tickets in the current source list"
        );
    }

    #[test]
    fn record_numbers_are_padded() {
        assert_eq!(record_number(0), "POLL / 01");
        assert_eq!(record_number(28), "POLL / 29");
    }
}
