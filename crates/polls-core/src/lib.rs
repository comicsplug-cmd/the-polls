//! Pure domain logic for The Polls: configuration, money, time, status
//! machines, validation, cryptography helpers and the rate limiter.
//!
//! This crate performs no I/O and contains no `unsafe` code. Everything here
//! is unit-testable without a database, network or clock.
#![forbid(unsafe_code)]

pub mod config;
pub mod crypto;
pub mod domain;
pub mod money;
pub mod ratelimit;
pub mod tally;
pub mod time;

pub use config::{Config, DEFAULT_TERMS_VERSION, TOGGLE_KEYS};
pub use domain::{
    BallotStatus, Candidate, Channel, Election, PollState, PublicStatus, ReceiptPublic,
    RosterStatus, Tally, TallyRow, VoteInitRequest, normalize_public_ref, poll_state,
    public_status, validate_location, vote_code_for, vote_code_prefix,
};
pub use money::{BASE_AMOUNT_KOBO, format_naira, transfer_gross_up};
pub use ratelimit::RateLimiter;
