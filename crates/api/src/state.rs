//! Shared application state.

use std::sync::Arc;

use sqlx::PgPool;

use crate::auth::tokens::TokenKeys;
use crate::config::Config;
use crate::rate_limit::RateLimiter;

/// State available to every handler.
#[derive(Clone)]
pub struct AppState {
    /// The PostgreSQL pool.
    pub pool: PgPool,
    /// Runtime configuration.
    pub config: Arc<Config>,
    /// Access token keys.
    pub tokens: Arc<TokenKeys>,
    /// Limiter for authentication endpoints.
    pub auth_limiter: Arc<RateLimiter>,
}

impl AppState {
    /// Builds the state from a pool and configuration.
    pub fn new(pool: PgPool, config: Config) -> anyhow::Result<Self> {
        let tokens = TokenKeys::new(config.jwt_secret.as_bytes(), config.access_token_ttl)?;
        let limiter = RateLimiter::new(
            config.auth_rate_limit_per_minute,
            std::time::Duration::from_secs(60),
        );
        Ok(Self {
            pool,
            tokens: Arc::new(tokens),
            auth_limiter: Arc::new(limiter),
            config: Arc::new(config),
        })
    }
}
