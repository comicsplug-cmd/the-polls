//! Shared imports.
//!
//! Every module in this crate needs the same slice of `std` and of the
//! dependency crates, so they are declared once here and pulled in with
//! `use crate::prelude::*`. This keeps a module's own import block reserved for
//! what is actually distinctive about it — which sibling modules it reaches
//! into — instead of repeating twelve identical lines in every file.
//!
//! Anything that is *not* a third-party or `std` import belongs in the module
//! that uses it, not here.

pub(crate) use std::{
    collections::HashMap,
    env,
    net::SocketAddr,
    str::FromStr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub(crate) use argon2::PasswordVerifier;
pub(crate) use axum::{
    Json, Router,
    body::Bytes,
    extract::{ConnectInfo, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
pub(crate) use chrono::{DateTime, Duration as ChronoDuration, Utc};
pub(crate) use hmac::{Hmac, Mac};
pub(crate) use rand::random;
pub(crate) use reqwest::Client;
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use serde_json::{Value, json};
pub(crate) use sha2::{Digest, Sha256, Sha512};
pub(crate) use sqlx::{FromRow, SqlitePool, sqlite::SqliteConnectOptions};
pub(crate) use subtle::ConstantTimeEq;
pub(crate) use tokio::time::interval;
pub(crate) use tower_http::{cors::CorsLayer, limit::RequestBodyLimitLayer};
pub(crate) use tracing::{error, info};
pub(crate) use tracing_subscriber::EnvFilter;

pub(crate) type HmacSha256 = Hmac<Sha256>;
pub(crate) type HmacSha512 = Hmac<Sha512>;
