//! Presentation formatting shared by pages and components.

use polls_core::domain::{PublicStatus, RosterStatus, Tally};
use polls_core::money::format_naira;
use polls_core::tally::{share_percent, sort_tally};

pub const SHARE_WATERMARK: &str = "THE POLLS · NOT INEC · A public mock poll";

pub fn naira(kobo: i64) -> String {
    format_naira(kobo)
}

pub fn human_status(status: &str) -> String {
    let words = status.replace('_', " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Checking".into(),
    }
}

pub fn roster_label(status: RosterStatus) -> &'static str {
    match status {
        RosterStatus::PendingQa => "Roster QA pending",
        RosterStatus::Ready => "Roster verified",
    }
}

pub fn public_status_label(status: PublicStatus) -> &'static str {
    match status {
        PublicStatus::PaymentPending => "Payment pending",
        PublicStatus::Counted => "Counted",
        PublicStatus::RefundInProgress => "Refund in progress",
        PublicStatus::Refunded => "Refunded",
        PublicStatus::RefundNeedsAttention => "Refund needs attention",
        PublicStatus::NotCounted => "Not counted",
    }
}

pub fn receipt_status_title(status: PublicStatus) -> &'static str {
    match status {
        PublicStatus::PaymentPending => "Payment not confirmed yet",
        PublicStatus::Counted => "Ballot counted",
        PublicStatus::RefundInProgress => "Refund in progress",
        PublicStatus::Refunded => "Refund processed",
        PublicStatus::RefundNeedsAttention => "Refund needs attention",
        PublicStatus::NotCounted => "Ballot not counted",
    }
}

pub fn receipt_status_text(status: PublicStatus) -> &'static str {
    match status {
        PublicStatus::PaymentPending => {
            "We are waiting for Paystack to confirm your payment. This page updates automatically."
        }
        PublicStatus::Counted => "Your verified ballot is included in the live tally.",
        PublicStatus::RefundInProgress => {
            "This payment could not be counted. A full refund request has been sent to Paystack."
        }
        PublicStatus::Refunded => "Paystack has confirmed that the refund was processed.",
        PublicStatus::RefundNeedsAttention => {
            "The refund request needs follow-up with Paystack. The support team has been alerted."
        }
        PublicStatus::NotCounted => {
            "This receipt is not counted. If a payment was completed, a refund request will be tracked here."
        }
    }
}

/// Share text for a tally. The last line is the disclaimer, so a shared result
/// always travels with its context.
pub fn share_text(tally: &Tally, url: &str) -> String {
    let sorted = sort_tally(&tally.results);
    let mut lines = vec![format!("{} — The Polls", tally.election), String::new()];
    if tally.total_counted <= 0 {
        lines.push("No ballots counted yet.".into());
    } else {
        let noun = if tally.total_counted == 1 {
            "ballot"
        } else {
            "ballots"
        };
        lines.push(format!("{} {noun} counted", tally.total_counted));
        for row in sorted.iter().take(3) {
            let percent = share_percent(row.total, tally.total_counted);
            lines.push(format!(
                "{} · {} — {} ({}%)",
                row.party, row.name, row.total, percent
            ));
        }
        if sorted.len() > 3 {
            lines.push(format!("+{} more on the site", sorted.len() - 3));
        }
    }
    lines.push(String::new());
    if !url.is_empty() {
        lines.push(url.to_owned());
    }
    lines.push(SHARE_WATERMARK.to_owned());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use polls_core::domain::TallyRow;

    fn tally() -> Tally {
        Tally {
            election: "President of Nigeria".into(),
            total_counted: 20,
            updated_at: None,
            results: vec![
                TallyRow {
                    party: "APC".into(),
                    name: "A".into(),
                    running_mate: None,
                    total: 9,
                },
                TallyRow {
                    party: "PDP".into(),
                    name: "B".into(),
                    running_mate: None,
                    total: 5,
                },
                TallyRow {
                    party: "LP".into(),
                    name: "C".into(),
                    running_mate: None,
                    total: 4,
                },
                TallyRow {
                    party: "ADC".into(),
                    name: "D".into(),
                    running_mate: None,
                    total: 2,
                },
            ],
        }
    }

    #[test]
    fn share_text_lists_top_three_and_ends_with_watermark() {
        let text = share_text(&tally(), "https://polls.example/election/x");
        assert!(text.starts_with("President of Nigeria — The Polls"));
        assert!(text.contains("20 ballots counted"));
        assert!(text.contains("APC · A — 9 (45%)"));
        assert!(text.contains("+1 more on the site"));
        assert!(text.ends_with(SHARE_WATERMARK));
    }

    #[test]
    fn share_text_handles_zero_ballots() {
        let mut t = tally();
        t.total_counted = 0;
        let text = share_text(&t, "");
        assert!(text.contains("No ballots counted yet."));
        assert!(!text.contains("(0%)"));
        assert!(text.ends_with(SHARE_WATERMARK));
    }

    #[test]
    fn human_status_formats_snake_case() {
        assert_eq!(
            human_status("refund_needs_attention"),
            "Refund needs attention"
        );
        assert_eq!(human_status(""), "Checking");
    }
}
