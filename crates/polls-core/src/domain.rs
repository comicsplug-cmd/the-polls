//! Domain types and pure state machines for elections, ballots, receipts and
//! ballot codes.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::crypto::{hmac256_hex, random_hex};
use crate::time::year_two_digits;

/// Public status shown on a receipt. Deliberately candidate-blind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PublicStatus {
    PaymentPending,
    Counted,
    RefundInProgress,
    Refunded,
    RefundNeedsAttention,
    NotCounted,
}

impl PublicStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PaymentPending => "payment_pending",
            Self::Counted => "counted",
            Self::RefundInProgress => "refund_in_progress",
            Self::Refunded => "refunded",
            Self::RefundNeedsAttention => "refund_needs_attention",
            Self::NotCounted => "not_counted",
        }
    }

    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Counted | Self::Refunded | Self::RefundNeedsAttention | Self::NotCounted
        )
    }
}

/// Internal ballot state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BallotStatus {
    Pending,
    Verifying,
    Counted,
    RefundPending,
    Refunding,
    Refunded,
    RefundFailed,
    Abandoned,
}

impl BallotStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Verifying => "verifying",
            Self::Counted => "counted",
            Self::RefundPending => "refund_pending",
            Self::Refunding => "refunding",
            Self::Refunded => "refunded",
            Self::RefundFailed => "refund_failed",
            Self::Abandoned => "abandoned",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "pending" => Self::Pending,
            "verifying" => Self::Verifying,
            "counted" => Self::Counted,
            "refund_pending" => Self::RefundPending,
            "refunding" => Self::Refunding,
            "refunded" => Self::Refunded,
            "refund_failed" => Self::RefundFailed,
            "abandoned" => Self::Abandoned,
            _ => return None,
        })
    }

    /// Terminal statuses are never settled or refunded again automatically.
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Counted
                | Self::RefundPending
                | Self::Refunding
                | Self::Refunded
                | Self::RefundFailed
        )
    }
}

impl fmt::Display for BallotStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Public receipt status mapping. Pending and verifying payments still read as
/// "payment pending"; abandoned checkouts read as "not counted".
pub const fn public_status(status: BallotStatus) -> PublicStatus {
    match status {
        BallotStatus::Pending | BallotStatus::Verifying => PublicStatus::PaymentPending,
        BallotStatus::Abandoned => PublicStatus::NotCounted,
        BallotStatus::Counted => PublicStatus::Counted,
        BallotStatus::RefundPending | BallotStatus::Refunding => PublicStatus::RefundInProgress,
        BallotStatus::Refunded => PublicStatus::Refunded,
        BallotStatus::RefundFailed => PublicStatus::RefundNeedsAttention,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Card,
    Transfer,
}

impl Channel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Card => "card",
            Self::Transfer => "transfer",
        }
    }
}

impl FromStr for Channel {
    type Err = &'static str;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "card" => Ok(Self::Card),
            "transfer" => Ok(Self::Transfer),
            _ => Err("Choose card or Pay with Transfer"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RosterStatus {
    PendingQa,
    Ready,
}

impl RosterStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PendingQa => "pending_qa",
            Self::Ready => "ready",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pending_qa" | "pending_final_legal_and_qa" => Some(Self::PendingQa),
            "ready" => Some(Self::Ready),
            _ => None,
        }
    }
}

/// What the public page should say about a poll right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollState {
    Open,
    Scheduled,
    Closed,
    ForceClosed,
    RosterPending,
    Excluded,
    CheckoutLocked,
}

impl PollState {
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Open)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Open => "VOTING OPEN",
            Self::Scheduled => "SCHEDULED",
            Self::Closed => "POLL CLOSED",
            Self::ForceClosed => "CLOSED BY OPERATOR",
            Self::RosterPending => "ROSTER QA PENDING",
            Self::Excluded => "NOT INCLUDED",
            Self::CheckoutLocked => "CHECKOUT LOCKED",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Election {
    pub id: i64,
    pub slug: String,
    pub title: String,
    pub region: String,
    pub election_date: String,
    pub open_at: i64,
    pub close_at: i64,
    pub included: bool,
    pub roster_status: RosterStatus,
    pub source_url: String,
    pub source_label: String,
    pub force_closed_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Candidate {
    pub id: i64,
    pub party: String,
    pub name: String,
    pub running_mate: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TallyRow {
    pub party: String,
    pub name: String,
    pub running_mate: Option<String>,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tally {
    pub election: String,
    pub total_counted: i64,
    pub updated_at: Option<i64>,
    pub results: Vec<TallyRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceiptPublic {
    pub receipt_id: String,
    pub ballot_code: Option<String>,
    pub poll: String,
    pub status: PublicStatus,
    pub created_at: i64,
    pub counted_at: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VoteInitRequest {
    pub election: String,
    pub candidate_party: String,
    #[serde(default)]
    pub country_code: Option<String>,
    #[serde(default)]
    pub state_code: Option<String>,
    pub accepted_terms: bool,
    pub terms_version: String,
    pub channel: Channel,
}

/// Decide the public state of a poll from its row, the effective config and
/// the current server time.
///
/// Demo mode is deliberately narrow: it requires a test key (checked inside
/// `Config::demo_active`) and only then bypasses roster and schedule gates so
/// the full payment loop can be rehearsed before launch. It never works with
/// a live key.
pub fn poll_state(election: &Election, config: &Config, now: i64) -> PollState {
    if !election.included {
        return PollState::Excluded;
    }
    if config.demo_active() {
        return if config.payments_ready() {
            PollState::Open
        } else {
            PollState::CheckoutLocked
        };
    }
    if election.roster_status != RosterStatus::Ready {
        return PollState::RosterPending;
    }
    if election.force_closed_at.is_some() {
        return PollState::ForceClosed;
    }
    if now > election.close_at {
        return PollState::Closed;
    }
    if !(config.open_polls_now || now >= election.open_at) {
        return PollState::Scheduled;
    }
    if !config.payments_ready() {
        return PollState::CheckoutLocked;
    }
    PollState::Open
}

/// The 36 states plus the FCT, with the codes used by the location selector.
pub const NIGERIAN_STATES: &[(&str, &str)] = &[
    ("AB", "Abia"),
    ("AD", "Adamawa"),
    ("AK", "Akwa Ibom"),
    ("AN", "Anambra"),
    ("BA", "Bauchi"),
    ("BY", "Bayelsa"),
    ("BE", "Benue"),
    ("BO", "Borno"),
    ("CR", "Cross River"),
    ("DE", "Delta"),
    ("EB", "Ebonyi"),
    ("ED", "Edo"),
    ("EK", "Ekiti"),
    ("EN", "Enugu"),
    ("FC", "FCT"),
    ("GO", "Gombe"),
    ("IM", "Imo"),
    ("JI", "Jigawa"),
    ("KD", "Kaduna"),
    ("KN", "Kano"),
    ("KT", "Katsina"),
    ("KE", "Kebbi"),
    ("KO", "Kogi"),
    ("KW", "Kwara"),
    ("LA", "Lagos"),
    ("NA", "Nasarawa"),
    ("NI", "Niger"),
    ("OG", "Ogun"),
    ("ON", "Ondo"),
    ("OS", "Osun"),
    ("OY", "Oyo"),
    ("PL", "Plateau"),
    ("RI", "Rivers"),
    ("SO", "Sokoto"),
    ("TA", "Taraba"),
    ("YO", "Yobe"),
    ("ZA", "Zamfara"),
];

pub fn validate_location(country: Option<&str>, state: Option<&str>) -> Result<(), &'static str> {
    if let Some(c) = country
        && (c.len() != 2 || !c.bytes().all(|b| b.is_ascii_uppercase()))
    {
        return Err("Choose a valid country code");
    }
    if let Some(s) = state
        && (country.unwrap_or("NG") != "NG" || !NIGERIAN_STATES.iter().any(|(code, _)| *code == s))
    {
        return Err("Choose a valid Nigerian state");
    }
    Ok(())
}

/// Accept either the private-path receipt id (`pr_` + 32 hex) or the
/// Paystack-derived public ballot code (`TP<YY>-XXXXXXXX-XXXXXXXX`).
pub fn normalize_public_ref(value: &str) -> Option<String> {
    let value = value.trim();
    if let Some(rest) = value
        .strip_prefix("pr_")
        .or_else(|| value.strip_prefix("PR_"))
    {
        return (rest.len() == 32 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| format!("pr_{}", rest.to_ascii_lowercase()));
    }
    let upper = value.to_ascii_uppercase();
    let parts: Vec<&str> = upper.split('-').collect();
    let prefix_ok = parts
        .first()
        .and_then(|part| part.strip_prefix("TP"))
        .is_some_and(|year| year.len() == 2 && year.bytes().all(|b| b.is_ascii_digit()));
    if parts.len() == 3
        && prefix_ok
        && parts[1].len() == 8
        && parts[2].len() == 8
        && parts[1..]
            .iter()
            .all(|part| part.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Some(upper);
    }
    None
}

pub fn new_receipt_id() -> String {
    format!("pr_{}", random_hex::<16>())
}

/// Paystack transaction reference. Only `-`, `.`, `=` and alphanumeric
/// characters are allowed by Paystack's initialize endpoint; an underscore
/// makes card checkout fail with an invalid-reference error while the transfer
/// charge endpoint may still accept it.
pub fn new_payment_reference() -> String {
    format!("poll-{}", random_hex::<16>())
}

pub fn vote_code_prefix(close_at: i64) -> String {
    format!("TP{}", year_two_digits(close_at))
}

/// Public ballot code: one-way HMAC of the verified Paystack transaction id,
/// scoped to the election. It never reveals the candidate or payment reference.
pub fn vote_code_for(
    key: &str,
    election_id: i64,
    close_at: i64,
    provider_transaction_id: &str,
) -> String {
    let digest = hmac256_hex(
        key,
        &format!("vote-code:{election_id}:{provider_transaction_id}"),
    )
    .to_uppercase();
    format!(
        "{}-{}-{}",
        vote_code_prefix(close_at),
        &digest[0..8],
        &digest[8..16]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn election(roster: RosterStatus, included: bool) -> Election {
        Election {
            id: 1,
            slug: "president-2027".into(),
            title: "President of Nigeria".into(),
            region: "Nigeria".into(),
            election_date: "2027-01-16".into(),
            open_at: 100,
            close_at: 200,
            included,
            roster_status: roster,
            source_url: "https://example.test".into(),
            source_label: "Source".into(),
            force_closed_at: None,
        }
    }

    fn ready_config() -> Config {
        let mut cfg = Config::from_source(|name| match name {
            "PUBLIC_BASE_URL" => Some("https://polls.example".into()),
            "API_PUBLIC_URL" => None,
            "PAYSTACK_SECRET_KEY" => Some("sk_live_testkey".into()),
            "DEVICE_FINGERPRINT_HMAC_KEY" => Some("device-key".into()),
            "CARD_FINGERPRINT_HMAC_KEY" => Some("card-key".into()),
            "ADMIN_PASSWORD_HASH" => Some("hash".into()),
            "ADMIN_SESSION_HMAC_KEY" => Some("session-key".into()),
            "COOKIE_SECURE" => Some("true".into()),
            "PAID_POLLING_ENABLED" => Some("true".into()),
            "PAYSTACK_FEE_PASS_THROUGH_CONFIRMED" => Some("true".into()),
            "TERMS_APPROVED" => Some("true".into()),
            "LEGAL_REVIEW_APPROVED" => Some("true".into()),
            "PAYSTACK_LIVE_APPROVED" => Some("true".into()),
            "ROSTER_VERIFICATION_APPROVED" => Some("true".into()),
            "PAYMENT_REFUND_REHEARSALS_COMPLETE" => Some("true".into()),
            "PRODUCTION_DOMAIN_CONFIGURED" => Some("true".into()),
            "BACKUPS_AND_RESTORE_VERIFIED" => Some("true".into()),
            "REFUND_RESERVE_READY" => Some("true".into()),
            "ADMIN_CONTROLS_VERIFIED" => Some("true".into()),
            _ => None,
        });
        cfg.open_polls_now = false;
        cfg
    }

    #[test]
    fn poll_state_follows_roster_schedule_and_gates() {
        let cfg = ready_config();
        assert!(cfg.payments_ready());
        assert_eq!(
            poll_state(&election(RosterStatus::Ready, true), &cfg, 150),
            PollState::Open
        );
        assert_eq!(
            poll_state(&election(RosterStatus::PendingQa, true), &cfg, 150),
            PollState::RosterPending
        );
        assert_eq!(
            poll_state(&election(RosterStatus::Ready, false), &cfg, 150),
            PollState::Excluded
        );
        assert_eq!(
            poll_state(&election(RosterStatus::Ready, true), &cfg, 50),
            PollState::Scheduled
        );
        assert_eq!(
            poll_state(&election(RosterStatus::Ready, true), &cfg, 250),
            PollState::Closed
        );
        let mut forced = election(RosterStatus::Ready, true);
        forced.force_closed_at = Some(150);
        assert_eq!(poll_state(&forced, &cfg, 150), PollState::ForceClosed);
    }

    #[test]
    fn early_open_ignores_open_at_but_not_close() {
        let mut cfg = ready_config();
        cfg.open_polls_now = true;
        assert_eq!(
            poll_state(&election(RosterStatus::Ready, true), &cfg, 50),
            PollState::Open
        );
        assert_eq!(
            poll_state(&election(RosterStatus::Ready, true), &cfg, 250),
            PollState::Closed
        );
    }

    #[test]
    fn checkout_locked_when_window_open_but_payments_not_ready() {
        let mut cfg = ready_config();
        cfg.paid_polling_enabled = false;
        assert_eq!(
            poll_state(&election(RosterStatus::Ready, true), &cfg, 150),
            PollState::CheckoutLocked
        );
    }

    #[test]
    fn demo_mode_requires_a_test_key() {
        let mut cfg = ready_config();
        cfg.demo_mode = true;
        // Live key + demo toggle must not enable demo behaviour.
        assert!(!cfg.demo_active());
        assert_eq!(
            poll_state(&election(RosterStatus::PendingQa, true), &cfg, 250),
            PollState::RosterPending
        );
        // Test key enables demo mode and bypasses roster/schedule.
        cfg.paystack_secret = Some("sk_test_abc".into());
        assert!(cfg.demo_active());
        assert_eq!(
            poll_state(&election(RosterStatus::PendingQa, true), &cfg, 250),
            PollState::Open
        );
    }

    #[test]
    fn public_status_mapping_is_candidate_blind() {
        assert_eq!(
            public_status(BallotStatus::Pending),
            PublicStatus::PaymentPending
        );
        assert_eq!(
            public_status(BallotStatus::Verifying),
            PublicStatus::PaymentPending
        );
        assert_eq!(
            public_status(BallotStatus::Abandoned),
            PublicStatus::NotCounted
        );
        assert_eq!(public_status(BallotStatus::Counted), PublicStatus::Counted);
        assert_eq!(
            public_status(BallotStatus::RefundPending),
            PublicStatus::RefundInProgress
        );
        assert_eq!(
            public_status(BallotStatus::Refunding),
            PublicStatus::RefundInProgress
        );
        assert_eq!(
            public_status(BallotStatus::Refunded),
            PublicStatus::Refunded
        );
        assert_eq!(
            public_status(BallotStatus::RefundFailed),
            PublicStatus::RefundNeedsAttention
        );
    }

    #[test]
    fn terminal_statuses() {
        for s in [
            BallotStatus::Counted,
            BallotStatus::RefundPending,
            BallotStatus::Refunding,
            BallotStatus::Refunded,
            BallotStatus::RefundFailed,
        ] {
            assert!(s.is_terminal());
        }
        for s in [
            BallotStatus::Pending,
            BallotStatus::Verifying,
            BallotStatus::Abandoned,
        ] {
            assert!(!s.is_terminal());
        }
    }

    #[test]
    fn normalizes_receipt_ids_and_ballot_codes() {
        assert_eq!(
            normalize_public_ref("PR_0123456789ABCDEF0123456789ABCDEF").as_deref(),
            Some("pr_0123456789abcdef0123456789abcdef")
        );
        assert_eq!(
            normalize_public_ref("tp26-1a2b3c4d-5e6f7a8b").as_deref(),
            Some("TP26-1A2B3C4D-5E6F7A8B")
        );
        assert_eq!(
            normalize_public_ref("TP27-1A2B3C4D-5E6F7A8B").as_deref(),
            Some("TP27-1A2B3C4D-5E6F7A8B")
        );
        assert_eq!(normalize_public_ref("pr_1234"), None);
        assert_eq!(normalize_public_ref("TPXX-1A2B3C4D-5E6F7A8B"), None);
        assert_eq!(normalize_public_ref("free text"), None);
    }

    #[test]
    fn vote_code_is_deterministic_and_scoped() {
        let close_at = 1_799_103_599;
        let a = vote_code_for("key", 1, close_at, "42");
        let b = vote_code_for("key", 1, close_at, "42");
        let other_election = vote_code_for("key", 2, close_at, "42");
        assert_eq!(a, b);
        assert_ne!(a, other_election);
        assert!(a.starts_with("TP27-"));
        assert_eq!(a.len(), 4 + 1 + 8 + 1 + 8);
    }

    #[test]
    fn payment_reference_uses_only_paystack_allowed_characters() {
        let reference = new_payment_reference();
        assert!(reference.starts_with("poll-"));
        assert!(
            reference
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'=')),
            "reference contains characters Paystack rejects: {reference}"
        );
        assert!(!reference.contains('_'));
    }

    #[test]
    fn location_validation() {
        assert!(validate_location(Some("NG"), Some("LA")).is_ok());
        assert!(validate_location(None, None).is_ok());
        assert!(validate_location(Some("ng"), None).is_err());
        assert!(validate_location(Some("GH"), Some("LA")).is_err());
        assert!(validate_location(Some("NG"), Some("XX")).is_err());
    }
}
