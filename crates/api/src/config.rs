//! Server configuration read from environment variables.

use std::fmt;
use std::net::SocketAddr;
use std::time::Duration;

/// Minimum accepted length of `JWT_SECRET` in bytes.
pub const MIN_SECRET_LEN: usize = 32;

/// Which browser origins may call the API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorsOrigins {
    /// No cross-origin access (the default). Native clients are unaffected.
    None,
    /// Any origin. Credentials are never allowed in this mode.
    Any,
    /// Only the listed origins.
    List(Vec<String>),
}

/// Runtime configuration.
#[derive(Clone)]
pub struct Config {
    /// PostgreSQL connection string. Never logged.
    pub database_url: String,
    /// Maximum pooled database connections.
    pub database_max_connections: u32,
    /// Address the HTTP server binds to.
    pub bind_addr: SocketAddr,
    /// HMAC secret for access tokens. Never logged.
    pub jwt_secret: String,
    /// Access token lifetime.
    pub access_token_ttl: Duration,
    /// Refresh token and session lifetime.
    pub refresh_token_ttl: Duration,
    /// Allowed CORS origins.
    pub cors_origins: CorsOrigins,
    /// Authentication requests allowed per client IP per minute.
    pub auth_rate_limit_per_minute: u32,
    /// Whether to take the client IP from `X-Forwarded-For` (only behind a trusted proxy).
    pub trust_proxy_headers: bool,
    /// Whether to apply database migrations at startup.
    pub run_migrations: bool,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("database_url", &"<redacted>")
            .field("database_max_connections", &self.database_max_connections)
            .field("bind_addr", &self.bind_addr)
            .field("jwt_secret", &"<redacted>")
            .field("access_token_ttl", &self.access_token_ttl)
            .field("refresh_token_ttl", &self.refresh_token_ttl)
            .field("cors_origins", &self.cors_origins)
            .field(
                "auth_rate_limit_per_minute",
                &self.auth_rate_limit_per_minute,
            )
            .field("trust_proxy_headers", &self.trust_proxy_headers)
            .field("run_migrations", &self.run_migrations)
            .finish()
    }
}

/// A missing or malformed environment variable.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// A required variable is not set.
    #[error("environment variable {0} is required")]
    Missing(&'static str),
    /// A variable has an unusable value.
    #[error("environment variable {name} is invalid: {reason}")]
    Invalid {
        /// The variable name.
        name: &'static str,
        /// Why it was rejected.
        reason: String,
    },
}

impl Config {
    /// Reads the configuration from the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Reads the configuration through `lookup`, which makes it testable.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |name: &str| {
            lookup(name)
                .map(|value| value.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let parse = |name: &'static str, default: u64| -> Result<u64, ConfigError> {
            match get(name) {
                None => Ok(default),
                Some(value) => value.parse().map_err(|_| ConfigError::Invalid {
                    name,
                    reason: format!("expected a whole number, got `{value}`"),
                }),
            }
        };
        let flag = |name: &'static str, default: bool| -> Result<bool, ConfigError> {
            match get(name).as_deref().map(str::to_ascii_lowercase).as_deref() {
                None => Ok(default),
                Some("1" | "true" | "yes" | "on") => Ok(true),
                Some("0" | "false" | "no" | "off") => Ok(false),
                Some(other) => Err(ConfigError::Invalid {
                    name,
                    reason: format!("expected true or false, got `{other}`"),
                }),
            }
        };

        let database_url = get("DATABASE_URL").ok_or(ConfigError::Missing("DATABASE_URL"))?;
        let jwt_secret = get("JWT_SECRET").ok_or(ConfigError::Missing("JWT_SECRET"))?;
        if jwt_secret.len() < MIN_SECRET_LEN {
            return Err(ConfigError::Invalid {
                name: "JWT_SECRET",
                reason: format!("must be at least {MIN_SECRET_LEN} bytes long"),
            });
        }
        let bind_addr = get("BIND_ADDR").unwrap_or_else(|| "0.0.0.0:8080".into());
        let bind_addr = bind_addr.parse().map_err(|_| ConfigError::Invalid {
            name: "BIND_ADDR",
            reason: format!("expected host:port, got `{bind_addr}`"),
        })?;

        let access = parse("ACCESS_TOKEN_TTL_SECONDS", 900)?;
        if !(60..=86_400).contains(&access) {
            return Err(ConfigError::Invalid {
                name: "ACCESS_TOKEN_TTL_SECONDS",
                reason: "must be between 60 and 86400".into(),
            });
        }
        let refresh_days = parse("REFRESH_TOKEN_TTL_DAYS", 30)?;
        if !(1..=365).contains(&refresh_days) {
            return Err(ConfigError::Invalid {
                name: "REFRESH_TOKEN_TTL_DAYS",
                reason: "must be between 1 and 365".into(),
            });
        }

        let cors_origins = match get("CORS_ALLOWED_ORIGINS").as_deref() {
            None => CorsOrigins::None,
            Some("*") => CorsOrigins::Any,
            Some(list) => CorsOrigins::List(
                list.split(',')
                    .map(|origin| origin.trim().trim_end_matches('/').to_owned())
                    .filter(|origin| !origin.is_empty())
                    .collect(),
            ),
        };

        let max_connections = u32::try_from(parse("DATABASE_MAX_CONNECTIONS", 10)?)
            .ok()
            .filter(|value| *value > 0)
            .ok_or(ConfigError::Invalid {
                name: "DATABASE_MAX_CONNECTIONS",
                reason: "must be a positive number".into(),
            })?;
        let rate = u32::try_from(parse("AUTH_RATE_LIMIT_PER_MINUTE", 20)?)
            .ok()
            .filter(|value| *value > 0)
            .ok_or(ConfigError::Invalid {
                name: "AUTH_RATE_LIMIT_PER_MINUTE",
                reason: "must be a positive number".into(),
            })?;

        Ok(Self {
            database_url,
            database_max_connections: max_connections,
            bind_addr,
            jwt_secret,
            access_token_ttl: Duration::from_secs(access),
            refresh_token_ttl: Duration::from_secs(refresh_days * 86_400),
            cors_origins,
            auth_rate_limit_per_minute: rate,
            trust_proxy_headers: flag("TRUST_PROXY_HEADERS", false)?,
            run_migrations: flag("RUN_MIGRATIONS", true)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn config(pairs: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        Config::from_lookup(|name| map.get(name).cloned())
    }

    const SECRET: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn requires_database_url_and_strong_secret() {
        assert!(matches!(
            config(&[("JWT_SECRET", SECRET)]),
            Err(ConfigError::Missing("DATABASE_URL"))
        ));
        assert!(matches!(
            config(&[("DATABASE_URL", "postgres://x"), ("JWT_SECRET", "short")]),
            Err(ConfigError::Invalid {
                name: "JWT_SECRET",
                ..
            })
        ));
    }

    #[test]
    fn applies_defaults_and_parses_overrides() {
        let defaults = config(&[("DATABASE_URL", "postgres://x"), ("JWT_SECRET", SECRET)]).unwrap();
        assert_eq!(defaults.access_token_ttl, Duration::from_secs(900));
        assert_eq!(defaults.cors_origins, CorsOrigins::None);
        assert!(defaults.run_migrations && !defaults.trust_proxy_headers);

        let custom = config(&[
            ("DATABASE_URL", "postgres://x"),
            ("JWT_SECRET", SECRET),
            (
                "CORS_ALLOWED_ORIGINS",
                "https://a.example/, https://b.example",
            ),
            ("TRUST_PROXY_HEADERS", "yes"),
            ("BIND_ADDR", "127.0.0.1:9000"),
        ])
        .unwrap();
        assert_eq!(
            custom.cors_origins,
            CorsOrigins::List(vec!["https://a.example".into(), "https://b.example".into()])
        );
        assert!(custom.trust_proxy_headers);
        assert_eq!(custom.bind_addr.port(), 9000);

        assert!(
            config(&[
                ("DATABASE_URL", "postgres://x"),
                ("JWT_SECRET", SECRET),
                ("ACCESS_TOKEN_TTL_SECONDS", "5"),
            ])
            .is_err()
        );
    }

    #[test]
    fn debug_output_redacts_secrets() {
        let config = config(&[
            ("DATABASE_URL", "postgres://user:pw@db/x"),
            ("JWT_SECRET", SECRET),
        ])
        .unwrap();
        let debug = format!("{config:?}");
        assert!(!debug.contains(SECRET) && !debug.contains("pw@db"));
    }
}
