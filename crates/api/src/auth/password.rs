//! Argon2id password hashing.
//!
//! Hashing is CPU- and memory-intensive, so it runs on Tokio's blocking pool
//! instead of stalling the async worker threads.

use anyhow::Context;
use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};

/// Hashes `password` into a PHC string (`$argon2id$v=19$...`) with a random salt.
pub async fn hash_password(password: String) -> anyhow::Result<String> {
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(password.as_bytes())
            .map(|hash| hash.to_string())
            .map_err(|error| anyhow::anyhow!("password hashing failed: {error}"))
    })
    .await
    .context("password hashing task panicked")?
}

/// Checks `password` against a stored PHC string.
///
/// Returns `Ok(false)` for a wrong password and an error only if the stored
/// hash is malformed.
pub async fn verify_password(password: String, stored: String) -> anyhow::Result<bool> {
    tokio::task::spawn_blocking(move || {
        let parsed = PasswordHash::new(&stored)
            .map_err(|error| anyhow::anyhow!("stored password hash is malformed: {error}"))?;
        Ok(Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok())
    })
    .await
    .context("password verification task panicked")?
}

/// A valid hash of a random value, verified when a login names an unknown
/// email so that response times do not reveal which accounts exist.
pub fn dummy_hash() -> &'static str {
    use std::sync::OnceLock;
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| {
        let mut secret = [0_u8; 16];
        rand::fill(&mut secret);
        Argon2::default()
            .hash_password(&secret)
            .map(|hash| hash.to_string())
            .unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hashes_are_salted_and_verify() {
        let first = hash_password("correct horse 7".into()).await.unwrap();
        let second = hash_password("correct horse 7".into()).await.unwrap();
        assert!(first.starts_with("$argon2id$"));
        assert_ne!(first, second, "each hash uses a fresh salt");
        assert!(
            verify_password("correct horse 7".into(), first.clone())
                .await
                .unwrap()
        );
        assert!(
            !verify_password("wrong horse 7".into(), first)
                .await
                .unwrap()
        );
        assert!(
            verify_password("x".into(), "not a hash".into())
                .await
                .is_err()
        );
        assert!(dummy_hash().starts_with("$argon2id$"));
    }
}
