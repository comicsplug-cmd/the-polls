use std::sync::Arc;

use polls_core::RateLimiter;
use polls_service::App;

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
