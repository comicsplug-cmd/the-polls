use std::sync::Arc;

use polls_core::RateLimiter;
use polls_service::App;

/// Shared state for HTTP handlers.
#[derive(Clone)]
pub struct WebState {
    pub app: Arc<App>,
    pub limits: Arc<RateLimiter>,
}

impl WebState {
    pub fn new(app: Arc<App>) -> Self {
        Self {
            app,
            limits: Arc::new(RateLimiter::new()),
        }
    }
}
