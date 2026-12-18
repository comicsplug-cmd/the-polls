use polls_store::StoreError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ServiceError {
    #[error("store error: {0}")]
    Store(#[from] StoreError),
    #[error("{0}")]
    Validation(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    Unauthorized(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    PaymentProvider(String),
    #[error("{0}")]
    Config(String),
    #[error("{0}")]
    Internal(String),
}

impl ServiceError {
    /// Stable machine-readable code for the JSON API error contract.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Store(_) => "store_fault",
            Self::Validation(_) => "invalid_request",
            Self::NotFound(_) => "not_found",
            Self::Conflict(_) => "conflict",
            Self::Unauthorized(_) => "unauthorized",
            Self::Forbidden(_) => "forbidden",
            Self::PaymentProvider(_) => "payment_provider_error",
            Self::Config(_) => "not_configured",
            Self::Internal(_) => "internal_error",
        }
    }

    /// HTTP status code for the error contract.
    pub fn http_status(&self) -> u16 {
        match self {
            Self::Validation(_) => 400,
            Self::Unauthorized(_) => 401,
            Self::Forbidden(_) => 403,
            Self::NotFound(_) => 404,
            Self::Conflict(_) => 409,
            Self::PaymentProvider(_) => 502,
            Self::Config(_) => 503,
            Self::Store(_) | Self::Internal(_) => 500,
        }
    }
}
