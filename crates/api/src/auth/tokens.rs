//! JWT access tokens and opaque refresh tokens.

use std::time::Duration;

use anyhow::Context;
use chrono::{DateTime, Utc};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

const ISSUER: &str = "softfern-tasks";
const AUDIENCE: &str = "softfern-tasks-api";

/// Claims carried by an access token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claims {
    /// The user id.
    pub sub: Uuid,
    /// The session id; revoking the session invalidates the token.
    pub sid: Uuid,
    /// Issued-at, seconds since the Unix epoch.
    pub iat: i64,
    /// Expiry, seconds since the Unix epoch.
    pub exp: i64,
    /// Issuer.
    pub iss: String,
    /// Audience.
    pub aud: String,
}

/// Signs and verifies access tokens.
#[derive(Clone)]
pub struct TokenKeys {
    encoding: EncodingKey,
    decoding: DecodingKey,
    validation: Validation,
    access_ttl: Duration,
}

impl std::fmt::Debug for TokenKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenKeys")
            .field("access_ttl", &self.access_ttl)
            .finish_non_exhaustive()
    }
}

impl TokenKeys {
    /// Creates HS256 keys from a secret.
    pub fn new(secret: &[u8], access_ttl: Duration) -> anyhow::Result<Self> {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.set_issuer(&[ISSUER]);
        validation.set_audience(&[AUDIENCE]);
        validation.set_required_spec_claims(&["exp", "iat", "iss", "aud", "sub"]);
        validation.leeway = 30;
        Ok(Self {
            encoding: EncodingKey::from_secret(secret).context("invalid JWT secret")?,
            decoding: DecodingKey::from_secret(secret).context("invalid JWT secret")?,
            validation,
            access_ttl,
        })
    }

    /// Access token lifetime in seconds.
    #[must_use]
    pub fn access_ttl_seconds(&self) -> i64 {
        i64::try_from(self.access_ttl.as_secs()).unwrap_or(i64::MAX)
    }

    /// Issues an access token for a user session.
    pub fn issue(
        &self,
        user_id: Uuid,
        session_id: Uuid,
        now: DateTime<Utc>,
    ) -> anyhow::Result<String> {
        let claims = Claims {
            sub: user_id,
            sid: session_id,
            iat: now.timestamp(),
            exp: now.timestamp() + self.access_ttl_seconds(),
            iss: ISSUER.into(),
            aud: AUDIENCE.into(),
        };
        jsonwebtoken::encode(&Header::new(Algorithm::HS256), &claims, &self.encoding)
            .context("could not sign access token")
    }

    /// Verifies signature, algorithm, issuer, audience, and expiry.
    pub fn verify(&self, token: &str) -> Option<Claims> {
        jsonwebtoken::decode::<Claims>(token, &self.decoding, &self.validation)
            .ok()
            .map(|data| data.claims)
    }
}

/// Creates a new random refresh token (256 bits, hex-encoded).
#[must_use]
pub fn new_refresh_token() -> String {
    let mut bytes = [0_u8; 32];
    rand::fill(&mut bytes);
    hex::encode(bytes)
}

/// The SHA-256 digest under which a refresh token is stored.
#[must_use]
pub fn hash_refresh_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> TokenKeys {
        TokenKeys::new(
            b"0123456789abcdef0123456789abcdef",
            Duration::from_secs(900),
        )
        .unwrap()
    }

    #[test]
    fn issued_tokens_verify_with_the_same_key_only() {
        let user = Uuid::new_v4();
        let session = Uuid::new_v4();
        let token = keys().issue(user, session, Utc::now()).unwrap();
        let claims = keys().verify(&token).expect("valid token");
        assert_eq!((claims.sub, claims.sid), (user, session));

        let other = TokenKeys::new(
            b"ffffffffffffffffffffffffffffffff",
            Duration::from_secs(900),
        )
        .unwrap();
        assert!(other.verify(&token).is_none());
        assert!(keys().verify("not.a.jwt").is_none());
    }

    #[test]
    fn expired_and_tampered_tokens_are_rejected() {
        let issued = Utc::now() - chrono::Duration::hours(2);
        let expired = keys()
            .issue(Uuid::new_v4(), Uuid::new_v4(), issued)
            .unwrap();
        assert!(keys().verify(&expired).is_none());

        let token = keys()
            .issue(Uuid::new_v4(), Uuid::new_v4(), Utc::now())
            .unwrap();
        let mut parts: Vec<&str> = token.split('.').collect();
        let forged_payload = {
            use base64_like::encode;
            encode(br#"{"sub":"00000000-0000-0000-0000-000000000000"}"#)
        };
        parts[1] = &forged_payload;
        assert!(keys().verify(&parts.join(".")).is_none());
    }

    #[test]
    fn refresh_tokens_are_random_and_hashed() {
        let first = new_refresh_token();
        let second = new_refresh_token();
        assert_eq!(first.len(), 64);
        assert_ne!(first, second);
        assert_eq!(hash_refresh_token(&first), hash_refresh_token(&first));
        assert_ne!(hash_refresh_token(&first), first);
    }

    /// Minimal unpadded base64url encoder for building a forged JWT payload.
    mod base64_like {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

        pub fn encode(input: &[u8]) -> String {
            let mut output = String::new();
            for chunk in input.chunks(3) {
                let b = [
                    chunk[0],
                    *chunk.get(1).unwrap_or(&0),
                    *chunk.get(2).unwrap_or(&0),
                ];
                let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
                for i in 0..=chunk.len() {
                    output.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
                }
            }
            output
        }
    }
}
