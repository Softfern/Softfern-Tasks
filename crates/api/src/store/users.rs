//! Users, sessions, and refresh tokens.

use chrono::{DateTime, Utc};
use softfern_tasks_shared::api::User;
use sqlx::{FromRow, PgExecutor};
use uuid::Uuid;

/// A user row including the password hash. Never serialized.
#[derive(Debug, FromRow)]
pub struct UserRecord {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    pub password_hash: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<UserRecord> for User {
    fn from(record: UserRecord) -> Self {
        Self {
            id: record.id,
            email: record.email,
            display_name: record.display_name,
            created_at: record.created_at,
            updated_at: record.updated_at,
        }
    }
}

pub async fn find_by_email<'e>(
    db: impl PgExecutor<'e>,
    email: &str,
) -> sqlx::Result<Option<UserRecord>> {
    sqlx::query_as::<_, UserRecord>(
        "SELECT id, email, display_name, password_hash, created_at, updated_at
         FROM users WHERE lower(email) = lower($1)",
    )
    .bind(email)
    .fetch_optional(db)
    .await
}

pub async fn find_by_id<'e>(db: impl PgExecutor<'e>, id: Uuid) -> sqlx::Result<Option<UserRecord>> {
    sqlx::query_as::<_, UserRecord>(
        "SELECT id, email, display_name, password_hash, created_at, updated_at FROM users WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(db)
    .await
}

pub async fn create<'e>(
    db: impl PgExecutor<'e>,
    email: &str,
    display_name: &str,
    password_hash: &str,
) -> sqlx::Result<UserRecord> {
    sqlx::query_as::<_, UserRecord>(
        "INSERT INTO users (id, email, display_name, password_hash)
         VALUES ($1, $2, $3, $4)
         RETURNING id, email, display_name, password_hash, created_at, updated_at",
    )
    .bind(Uuid::new_v4())
    .bind(email)
    .bind(display_name)
    .bind(password_hash)
    .fetch_one(db)
    .await
}

pub async fn update_profile<'e>(
    db: impl PgExecutor<'e>,
    id: Uuid,
    display_name: Option<&str>,
    email: Option<&str>,
) -> sqlx::Result<UserRecord> {
    sqlx::query_as::<_, UserRecord>(
        "UPDATE users SET display_name = COALESCE($2, display_name),
                          email = COALESCE($3, email), updated_at = now()
         WHERE id = $1
         RETURNING id, email, display_name, password_hash, created_at, updated_at",
    )
    .bind(id)
    .bind(display_name)
    .bind(email)
    .fetch_one(db)
    .await
}

pub async fn set_password<'e>(
    db: impl PgExecutor<'e>,
    id: Uuid,
    password_hash: &str,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE users SET password_hash = $2, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(password_hash)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn create_session<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    expires_at: DateTime<Utc>,
) -> sqlx::Result<Uuid> {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO sessions (id, user_id, expires_at) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(user_id)
        .bind(expires_at)
        .execute(db)
        .await?;
    Ok(id)
}

pub async fn revoke_session<'e>(db: impl PgExecutor<'e>, session_id: Uuid) -> sqlx::Result<()> {
    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL")
        .bind(session_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Revokes every active session of a user except `keep`.
pub async fn revoke_user_sessions<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    keep: Option<Uuid>,
) -> sqlx::Result<u64> {
    let result = sqlx::query(
        "UPDATE sessions SET revoked_at = now()
         WHERE user_id = $1 AND revoked_at IS NULL AND ($2::uuid IS NULL OR id != $2)",
    )
    .bind(user_id)
    .bind(keep)
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}

pub async fn insert_refresh_token<'e>(
    db: impl PgExecutor<'e>,
    session_id: Uuid,
    user_id: Uuid,
    token_hash: &str,
    expires_at: DateTime<Utc>,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO refresh_tokens (id, session_id, user_id, token_hash, expires_at)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(Uuid::new_v4())
    .bind(session_id)
    .bind(user_id)
    .bind(token_hash)
    .bind(expires_at)
    .execute(db)
    .await?;
    Ok(())
}

/// A refresh token joined with the state of its session.
#[derive(Debug, FromRow)]
pub struct RefreshRecord {
    pub id: Uuid,
    pub session_id: Uuid,
    pub user_id: Uuid,
    pub expires_at: DateTime<Utc>,
    pub used_at: Option<DateTime<Utc>>,
    pub session_revoked_at: Option<DateTime<Utc>>,
    pub session_expires_at: DateTime<Utc>,
}

pub async fn find_refresh_token<'e>(
    db: impl PgExecutor<'e>,
    token_hash: &str,
) -> sqlx::Result<Option<RefreshRecord>> {
    sqlx::query_as::<_, RefreshRecord>(
        "SELECT r.id, r.session_id, r.user_id, r.expires_at, r.used_at,
                s.revoked_at AS session_revoked_at, s.expires_at AS session_expires_at
         FROM refresh_tokens r JOIN sessions s ON s.id = r.session_id
         WHERE r.token_hash = $1",
    )
    .bind(token_hash)
    .fetch_optional(db)
    .await
}

/// Atomically marks a refresh token as used. Returns `false` if another
/// request used it first.
pub async fn consume_refresh_token<'e>(db: impl PgExecutor<'e>, id: Uuid) -> sqlx::Result<bool> {
    let result =
        sqlx::query("UPDATE refresh_tokens SET used_at = now() WHERE id = $1 AND used_at IS NULL")
            .bind(id)
            .execute(db)
            .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn touch_session<'e>(db: impl PgExecutor<'e>, session_id: Uuid) -> sqlx::Result<()> {
    sqlx::query("UPDATE sessions SET last_used_at = now() WHERE id = $1")
        .bind(session_id)
        .execute(db)
        .await?;
    Ok(())
}
