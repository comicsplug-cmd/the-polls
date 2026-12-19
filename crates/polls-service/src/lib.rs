//! Application services for The Polls: vote initialisation, Paystack
//! settlement and refunds, webhook dispatch, background reconciliation,
//! retention and admin operations. No `unsafe` code.
#![forbid(unsafe_code)]

pub mod admin;
pub mod error;
pub mod google;
pub mod metrics;
pub mod paystack;
pub mod refunds;
pub mod secrets;
pub mod settlement;
pub mod state;
pub mod vote;
pub mod webhook;
pub mod workers;

pub use error::ServiceError;
pub use state::App;
