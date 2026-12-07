//! The signed-in account used for synchronization.
//!
//! Tokens are stored in the application data directory in a file readable
//! only by the current user (on Unix). They are never written to logs: the
//! [`Debug`] implementation redacts them.

use std::fmt;
use std::io::Write;
use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use softfern_tasks_shared::api::User;

/// Credentials for one account on one server.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// Server the account belongs to.
    pub server_url: String,
    /// The signed-in user.
    pub user: User,
    /// Short-lived bearer token.
    pub access_token: String,
    /// When the access token expires.
    pub access_expires_at: DateTime<Utc>,
    /// Single-use token for obtaining new tokens.
    pub refresh_token: String,
    /// When the refresh token expires.
    pub refresh_expires_at: DateTime<Utc>,
}

impl fmt::Debug for Session {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Session")
            .field("server_url", &self.server_url)
            .field("user_id", &self.user.id)
            .field("access_token", &"[redacted]")
            .field("access_expires_at", &self.access_expires_at)
            .field("refresh_token", &"[redacted]")
            .field("refresh_expires_at", &self.refresh_expires_at)
            .finish()
    }
}

impl Session {
    /// Builds a session from an authentication response.
    #[must_use]
    pub fn from_auth(server_url: &str, response: softfern_tasks_shared::api::AuthResponse) -> Self {
        let now = Utc::now();
        Self {
            server_url: server_url.to_owned(),
            user: response.user,
            access_token: response.access_token,
            access_expires_at: now + chrono::Duration::seconds(response.expires_in),
            refresh_token: response.refresh_token,
            refresh_expires_at: now + chrono::Duration::seconds(response.refresh_expires_in),
        }
    }

    /// Whether the access token should be renewed before use.
    #[must_use]
    pub fn access_expired(&self, now: DateTime<Utc>) -> bool {
        self.access_expires_at - chrono::Duration::seconds(30) <= now
    }

    /// Whether the refresh token can no longer be used.
    #[must_use]
    pub fn refresh_expired(&self, now: DateTime<Utc>) -> bool {
        self.refresh_expires_at <= now
    }

    /// Reads a stored session. Missing or unreadable files yield `None`.
    #[must_use]
    pub fn load(path: &Path) -> Option<Self> {
        let contents = std::fs::read_to_string(path).ok()?;
        match serde_json::from_str(&contents) {
            Ok(session) => Some(session),
            Err(error) => {
                tracing::warn!(%error, "stored session is unreadable; signing out");
                None
            }
        }
    }

    /// Writes the session atomically with owner-only permissions.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be written.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        let temporary = path.with_extension("json.tmp");
        {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&temporary)?;
            file.write_all(&json)?;
            file.sync_all()?;
        }
        std::fs::rename(&temporary, path)
    }

    /// Removes a stored session.
    ///
    /// # Errors
    ///
    /// Fails when the file exists but cannot be removed.
    pub fn clear(path: &Path) -> std::io::Result<()> {
        match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn sample() -> Session {
        let now = Utc::now();
        Session {
            server_url: "http://localhost:8080".into(),
            user: User {
                id: uuid::Uuid::new_v4(),
                email: "ada@example.com".into(),
                display_name: "Ada".into(),
                created_at: now,
                updated_at: now,
            },
            access_token: "access-secret".into(),
            access_expires_at: now + chrono::Duration::minutes(15),
            refresh_token: "refresh-secret".into(),
            refresh_expires_at: now + chrono::Duration::days(30),
        }
    }

    #[test]
    fn debug_output_hides_tokens() {
        let output = format!("{:?}", sample());
        assert!(!output.contains("access-secret"));
        assert!(!output.contains("refresh-secret"));
    }

    #[test]
    fn saves_loads_and_clears() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nested").join("session.json");
        assert!(Session::load(&path).is_none());
        let session = sample();
        session.save(&path).unwrap();
        assert_eq!(Session::load(&path), Some(session));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        Session::clear(&path).unwrap();
        assert!(Session::load(&path).is_none());
        Session::clear(&path).unwrap();
    }

    #[test]
    fn expiry_checks() {
        let session = sample();
        let now = Utc::now();
        assert!(!session.access_expired(now));
        assert!(session.access_expired(now + chrono::Duration::minutes(15)));
        assert!(!session.refresh_expired(now));
    }
}
