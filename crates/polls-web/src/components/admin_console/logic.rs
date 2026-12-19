use polls_core::domain::RosterStatus;
use polls_core::time::format_datetime_wat;

use crate::shared::format::{naira, public_status_label};

#[derive(Debug, Clone, Copy)]
pub struct SettingItemDef {
    pub key: &'static str,
    pub label: &'static str,
    pub help: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct SettingGroupDef {
    pub title: &'static str,
    pub blurb: &'static str,
    pub items: &'static [SettingItemDef],
}

pub const SETTING_GROUPS: &[SettingGroupDef] = &[
    SettingGroupDef {
        title: "Payments & schedule",
        blurb: "Operates the poll day to day. Every switch applies immediately and is recorded against your admin account.",
        items: &[
            SettingItemDef {
                key: "paid_polling_enabled",
                label: "Paid polling",
                help: "Master switch for checkout. In live mode it still needs every launch sign-off below.",
            },
            SettingItemDef {
                key: "demo_mode",
                label: "Test mode",
                help: "Paystack test keys only. Bypasses roster and schedule gates for rehearsal; no real money moves.",
            },
            SettingItemDef {
                key: "open_polls_now",
                label: "Open polls early",
                help: "Ignores the scheduled opening time. Closing time and force-close still apply.",
            },
            SettingItemDef {
                key: "fee_pass_through_confirmed",
                label: "Paystack fee pass-through",
                help: "The Paystack fee is added to the payer total and shown in full before payment.",
            },
        ],
    },
    SettingGroupDef {
        title: "Launch sign-offs",
        blurb: "The attestations live mode legally depends on. Turning these on is signing them off — each one is audit-logged.",
        items: &[
            SettingItemDef {
                key: "terms_approved",
                label: "Terms published",
                help: "Final terms are published, not draft.",
            },
            SettingItemDef {
                key: "legal_review_approved",
                label: "Legal review",
                help: "Legal review of the paid mock poll is complete.",
            },
            SettingItemDef {
                key: "paystack_live_approved",
                label: "Paystack live approval",
                help: "The live Paystack account is approved for this use.",
            },
            SettingItemDef {
                key: "roster_verification_approved",
                label: "Candidate roster verified",
                help: "Rosters checked against the current official INEC lists.",
            },
            SettingItemDef {
                key: "payment_refund_rehearsals_complete",
                label: "Payment & refund rehearsals",
                help: "Card, transfer and refund paths have been rehearsed end to end.",
            },
            SettingItemDef {
                key: "production_domain_configured",
                label: "Permanent domain",
                help: "The permanent production domain is configured over HTTPS.",
            },
            SettingItemDef {
                key: "backups_and_restore_verified",
                label: "Backup & restore verified",
                help: "Database backup and restore have been verified.",
            },
            SettingItemDef {
                key: "refund_reserve_ready",
                label: "Refund reserve ready",
                help: "Funds are reserved to cover refunds and provider fees.",
            },
            SettingItemDef {
                key: "admin_controls_verified",
                label: "Admin controls verified",
                help: "Accounts, sessions and the audit trail have been checked.",
            },
        ],
    },
];

pub fn notice_message(code: &str) -> Option<&'static str> {
    Some(match code {
        "signed_in" => "Signed in to the restricted admin console.",
        "signed_out" => "Signed out. The session was deleted on the server.",
        "setting_saved" => "Setting saved. The change is recorded in the audit trail.",
        "roster_saved" => "Roster status saved. The change is recorded in the audit trail.",
        "closed" => "Poll force-closed. New ballots are refused immediately.",
        "reopened" => "Poll reopened. The force-close is cleared.",
        "refund_submitted" => {
            "Refund request sent to Paystack; check again for its processed status."
        }
        "refund_processed" => "Paystack reports the refund processed.",
        "refund_needs_attention" => {
            "Paystack rejected or flagged the refund request; it needs attention."
        }
        "refund_checked" => "Refund status refreshed from Paystack.",
        "surplus_refunded" => "Surplus refund request sent to Paystack.",
        "account_created" => "Admin account created. They can sign in now.",
        "account_updated" => "Admin account updated.",
        "password_changed" => "Password changed. Other sessions for your account were signed out.",
        "keys_saved" => {
            "Paystack keys verified and saved. The console key now overrides the environment value."
        }
        "keys_removed" => "Console Paystack keys removed. Environment values apply again.",
        "google_saved" => "Google sign-in settings saved. The allowlist is active immediately.",
        "google_removed" => "Google sign-in settings removed from the console.",
        "rosters_verified" => {
            "Every pending roster in this race family was marked verified. Recorded in the audit trail."
        }
        _ => return None,
    })
}

pub fn roster_options() -> [(&'static str, &'static str); 2] {
    [
        (RosterStatus::PendingQa.as_str(), "Roster QA pending"),
        (
            RosterStatus::Ready.as_str(),
            "Roster verified (ready to open)",
        ),
    ]
}

pub fn format_time(ts: i64) -> String {
    format_datetime_wat(ts)
}

pub fn money(kobo: Option<i64>) -> String {
    match kobo {
        Some(value) => naira(value),
        None => "—".into(),
    }
}

pub fn ballot_status_label(status: &str) -> String {
    status.replace('_', " ")
}

pub fn public_status_human(status: &str) -> String {
    match status {
        "payment_pending" => {
            public_status_label(polls_core::PublicStatus::PaymentPending).to_owned()
        }
        "counted" => public_status_label(polls_core::PublicStatus::Counted).to_owned(),
        "refund_in_progress" => {
            public_status_label(polls_core::PublicStatus::RefundInProgress).to_owned()
        }
        "refunded" => public_status_label(polls_core::PublicStatus::Refunded).to_owned(),
        "refund_needs_attention" => {
            public_status_label(polls_core::PublicStatus::RefundNeedsAttention).to_owned()
        }
        "not_counted" => public_status_label(polls_core::PublicStatus::NotCounted).to_owned(),
        other => other.replace('_', " "),
    }
}

/// Whether the full refund retry action is offered for a queue row.
pub fn can_retry_full_refund(ballot_status: &str, refund_status: Option<&str>) -> bool {
    matches!(ballot_status, "refund_pending" | "refund_failed")
        && matches!(refund_status, None | Some("failed" | "rejected"))
}

/// Whether a surplus refund can be offered for a counted payment.
pub fn can_refund_surplus(
    ballot_status: &str,
    actual: Option<i64>,
    requested: i64,
    refund_status: Option<&str>,
) -> bool {
    ballot_status == "counted"
        && actual.is_some_and(|a| a > requested)
        && matches!(refund_status, None | Some("failed" | "rejected"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use polls_core::TOGGLE_KEYS;

    #[test]
    fn setting_groups_cover_every_server_toggle_once() {
        let mut keys: Vec<&str> = SETTING_GROUPS
            .iter()
            .flat_map(|group| group.items.iter().map(|item| item.key))
            .collect();
        let mut expected: Vec<&str> = TOGGLE_KEYS.to_vec();
        keys.sort_unstable();
        expected.sort_unstable();
        assert_eq!(keys, expected);
    }

    #[test]
    fn every_setting_has_label_and_help() {
        for group in SETTING_GROUPS {
            assert!(!group.title.is_empty());
            assert!(!group.blurb.is_empty());
            for item in group.items {
                assert!(!item.label.is_empty());
                assert!(!item.help.is_empty());
            }
        }
    }

    #[test]
    fn notice_codes_map_to_messages() {
        assert!(notice_message("signed_in").is_some());
        assert!(notice_message("closed").is_some());
        assert!(notice_message("unknown").is_none());
    }

    #[test]
    fn refund_action_rules() {
        assert!(can_retry_full_refund("refund_pending", None));
        assert!(can_retry_full_refund("refund_failed", Some("failed")));
        assert!(!can_retry_full_refund("refund_pending", Some("pending")));
        assert!(!can_retry_full_refund("counted", None));
        assert!(can_refund_surplus("counted", Some(11_000), 10_000, None));
        assert!(!can_refund_surplus("counted", Some(10_000), 10_000, None));
        assert!(!can_refund_surplus(
            "counted",
            Some(11_000),
            10_000,
            Some("pending")
        ));
        assert!(!can_refund_surplus(
            "refund_pending",
            Some(11_000),
            10_000,
            None
        ));
    }

    #[test]
    fn money_formats_or_dash() {
        assert_eq!(money(Some(10_000)), "₦100.00");
        assert_eq!(money(None), "—");
    }
}
