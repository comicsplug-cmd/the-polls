use polls_core::domain::{PollState, RosterStatus};
use polls_core::time::format_date_long;

pub fn state_heading(state: PollState) -> &'static str {
    match state {
        PollState::Open => "Voting is open",
        PollState::Scheduled => "Voting has not opened yet",
        PollState::Closed => "This poll has closed",
        PollState::ForceClosed => "This poll was closed by the operator",
        PollState::RosterPending => "Roster verification is pending",
        PollState::Excluded => "This poll is not included",
        PollState::CheckoutLocked => "Checkout is locked",
    }
}

pub fn state_body(state: PollState, open_at: i64, roster: RosterStatus) -> String {
    match state {
        PollState::Open => String::new(),
        PollState::Scheduled => format!(
            "Voting is planned to open {}. Selecting a ticket now does not submit or save a ballot.",
            format_date_long(open_at)
        ),
        PollState::Closed => "Standings are now read-only and the final count stands. Receipts remain available.".into(),
        PollState::ForceClosed => "Standings are now read-only and the final count stands. Receipts remain available.".into(),
        PollState::RosterPending => format!(
            "This roster is marked \"{}\". Paid voting opens only after the official list is checked and an operator signs it off.",
            match roster {
                RosterStatus::PendingQa => "QA pending",
                RosterStatus::Ready => "ready",
            }
        ),
        PollState::Excluded => "The roster and poll launch checks must be complete before voting can open.".into(),
        PollState::CheckoutLocked => "The voting window is open, but checkout is not enabled yet. This is usually a launch configuration step.".into(),
    }
}

pub fn submit_hint(state: PollState) -> &'static str {
    match state {
        PollState::Open => "Choose a ticket, accept the terms, then continue to secure payment.",
        PollState::Closed | PollState::ForceClosed => "This poll has closed.",
        PollState::Scheduled => "Voting has not opened yet.",
        PollState::RosterPending => "The candidate roster is still being verified.",
        PollState::Excluded => "This poll is not included in paid polling.",
        PollState::CheckoutLocked => "Checkout is locked until payments are configured.",
    }
}

pub fn transfer_total_note() -> String {
    let total = polls_core::money::transfer_gross_up(polls_core::money::BASE_AMOUNT_KOBO);
    let fee = total - polls_core::money::BASE_AMOUNT_KOBO;
    format!(
        "Pay with Transfer total: {} (₦100 ballot + estimated {} fee).",
        polls_core::money::format_naira(total),
        polls_core::money::format_naira(fee)
    )
}

pub fn transfer_total_amount() -> String {
    polls_core::money::format_naira(polls_core::money::transfer_gross_up(
        polls_core::money::BASE_AMOUNT_KOBO,
    ))
}

pub fn transfer_fee_note() -> String {
    polls_core::money::format_naira(
        polls_core::money::transfer_gross_up(polls_core::money::BASE_AMOUNT_KOBO)
            - polls_core::money::BASE_AMOUNT_KOBO,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_has_heading_and_body() {
        for state in [
            PollState::Open,
            PollState::Scheduled,
            PollState::Closed,
            PollState::ForceClosed,
            PollState::RosterPending,
            PollState::Excluded,
            PollState::CheckoutLocked,
        ] {
            assert!(!state_heading(state).is_empty());
            assert!(!submit_hint(state).is_empty());
            if state != PollState::Open {
                assert!(!state_body(state, 1_798_239_600, RosterStatus::PendingQa).is_empty());
            }
        }
    }

    #[test]
    fn scheduled_body_includes_open_date() {
        let body = state_body(PollState::Scheduled, 1_798_239_600, RosterStatus::Ready);
        assert!(body.contains("26 December 2026"));
    }

    #[test]
    fn transfer_note_shows_total_and_fee() {
        let note = transfer_total_note();
        assert!(note.contains("₦101.54"));
        assert!(note.contains("₦1.54"));
        assert_eq!(transfer_fee_note(), "₦1.54");
    }
}
