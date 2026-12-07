//! `/api/v1/auth` – registration, login, token refresh, logout, and profile.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::Utc;
use softfern_tasks_shared::api::{
    AuthResponse, ChangePasswordRequest, ErrorResponse, LoginRequest, LogoutRequest,
    RefreshRequest, RegisterRequest, UpdateProfileRequest, User,
};
use softfern_tasks_shared::validation::{MAX_PASSWORD_LEN, normalize_email};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::auth::password::{dummy_hash, hash_password, verify_password};
use crate::auth::tokens::{hash_refresh_token, new_refresh_token};
use crate::error::{ApiError, ApiResult};
use crate::extract::ApiJson;
use crate::state::AppState;
use crate::store::users;

const INVALID_LOGIN: &str = "The email address or password is incorrect.";
const INVALID_REFRESH: &str = "The refresh token is invalid or expired.";

fn refresh_ttl(state: &AppState) -> chrono::Duration {
    chrono::Duration::from_std(state.config.refresh_token_ttl).unwrap_or(chrono::Duration::days(30))
}

/// Creates a refresh token for `session_id` and signs a matching access token.
async fn issue(
    conn: &mut PgConnection,
    state: &AppState,
    user: users::UserRecord,
    session_id: Uuid,
) -> ApiResult<AuthResponse> {
    let now = Utc::now();
    let ttl = refresh_ttl(state);
    let refresh_token = new_refresh_token();
    users::insert_refresh_token(
        &mut *conn,
        session_id,
        user.id,
        &hash_refresh_token(&refresh_token),
        now + ttl,
    )
    .await?;
    let access_token = state.tokens.issue(user.id, session_id, now)?;
    Ok(AuthResponse {
        access_token,
        token_type: "Bearer".into(),
        expires_in: state.tokens.access_ttl_seconds(),
        refresh_token,
        refresh_expires_in: ttl.num_seconds(),
        user: user.into(),
    })
}

/// Create an account and start a session.
#[utoipa::path(
    post, path = "/api/v1/auth/register", tag = "Authentication",
    request_body = RegisterRequest,
    responses(
        (status = 201, description = "Account created", body = AuthResponse),
        (status = 409, description = "Email already registered", body = ErrorResponse),
        (status = 422, description = "Invalid fields", body = ErrorResponse),
        (status = 429, description = "Too many attempts", body = ErrorResponse),
    )
)]
pub async fn register(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<RegisterRequest>,
) -> ApiResult<(StatusCode, Json<AuthResponse>)> {
    body.validate()?;
    let email = normalize_email(&body.email);
    let password_hash = hash_password(body.password).await?;

    let mut tx = state.pool.begin().await?;
    if users::find_by_email(&mut *tx, &email).await?.is_some() {
        return Err(ApiError::Conflict(
            "An account with this email address already exists.".into(),
        ));
    }
    let user = users::create(&mut *tx, &email, body.display_name.trim(), &password_hash)
        .await
        .map_err(|error| match ApiError::from(error) {
            ApiError::Conflict(_) => {
                ApiError::Conflict("An account with this email address already exists.".into())
            }
            other => other,
        })?;
    let session =
        users::create_session(&mut *tx, user.id, Utc::now() + refresh_ttl(&state)).await?;
    let response = issue(&mut tx, &state, user, session).await?;
    tx.commit().await?;
    tracing::info!(user_id = %response.user.id, "account registered");
    Ok((StatusCode::CREATED, Json(response)))
}

/// Sign in with email and password.
#[utoipa::path(
    post, path = "/api/v1/auth/login", tag = "Authentication",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "Signed in", body = AuthResponse),
        (status = 401, description = "Wrong email or password", body = ErrorResponse),
        (status = 429, description = "Too many attempts", body = ErrorResponse),
    )
)]
pub async fn login(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<LoginRequest>,
) -> ApiResult<Json<AuthResponse>> {
    if body.password.chars().count() > MAX_PASSWORD_LEN {
        return Err(ApiError::Unauthorized(INVALID_LOGIN));
    }
    let user = users::find_by_email(&state.pool, &normalize_email(&body.email)).await?;
    let Some(user) = user else {
        // Spend the same time as a real verification to avoid account enumeration.
        let _ = verify_password(body.password, dummy_hash().to_owned()).await;
        return Err(ApiError::Unauthorized(INVALID_LOGIN));
    };
    if !verify_password(body.password, user.password_hash.clone()).await? {
        tracing::info!(user_id = %user.id, "failed login attempt");
        return Err(ApiError::Unauthorized(INVALID_LOGIN));
    }
    let mut tx = state.pool.begin().await?;
    let session =
        users::create_session(&mut *tx, user.id, Utc::now() + refresh_ttl(&state)).await?;
    let response = issue(&mut tx, &state, user, session).await?;
    tx.commit().await?;
    Ok(Json(response))
}

/// Exchange a refresh token for a new token pair.
///
/// Refresh tokens are single-use. Presenting a token that was already used
/// revokes the whole session, because it indicates the token was stolen.
#[utoipa::path(
    post, path = "/api/v1/auth/refresh", tag = "Authentication",
    request_body = RefreshRequest,
    responses(
        (status = 200, description = "New tokens issued", body = AuthResponse),
        (status = 401, description = "Invalid, expired, reused, or revoked token", body = ErrorResponse),
        (status = 429, description = "Too many attempts", body = ErrorResponse),
    )
)]
pub async fn refresh(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<RefreshRequest>,
) -> ApiResult<Json<AuthResponse>> {
    let hash = hash_refresh_token(body.refresh_token.trim());
    let mut tx = state.pool.begin().await?;
    let record = users::find_refresh_token(&mut *tx, &hash)
        .await?
        .ok_or(ApiError::Unauthorized(INVALID_REFRESH))?;
    let now = Utc::now();
    if record.session_revoked_at.is_some()
        || record.session_expires_at <= now
        || record.expires_at <= now
    {
        return Err(ApiError::Unauthorized(INVALID_REFRESH));
    }
    if record.used_at.is_some() || !users::consume_refresh_token(&mut *tx, record.id).await? {
        users::revoke_session(&mut *tx, record.session_id).await?;
        tx.commit().await?;
        tracing::warn!(user_id = %record.user_id, session_id = %record.session_id,
            "refresh token reuse detected; session revoked");
        return Err(ApiError::Unauthorized(INVALID_REFRESH));
    }
    let user = users::find_by_id(&mut *tx, record.user_id)
        .await?
        .ok_or(ApiError::Unauthorized(INVALID_REFRESH))?;
    users::touch_session(&mut *tx, record.session_id).await?;
    let response = issue(&mut tx, &state, user, record.session_id).await?;
    tx.commit().await?;
    Ok(Json(response))
}

/// End a session, or every session of the user.
///
/// Authenticated by the refresh token itself, so it works even when the
/// access token has expired. Unknown tokens are ignored.
#[utoipa::path(
    post, path = "/api/v1/auth/logout", tag = "Authentication",
    request_body = LogoutRequest,
    responses((status = 204, description = "Signed out"))
)]
pub async fn logout(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<LogoutRequest>,
) -> ApiResult<StatusCode> {
    let hash = hash_refresh_token(body.refresh_token.trim());
    if let Some(record) = users::find_refresh_token(&state.pool, &hash).await? {
        if body.all_sessions {
            users::revoke_user_sessions(&state.pool, record.user_id, None).await?;
        } else {
            users::revoke_session(&state.pool, record.session_id).await?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The signed-in user.
#[utoipa::path(
    get, path = "/api/v1/auth/me", tag = "Authentication",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Current user", body = User),
        (status = 401, description = "Not signed in", body = ErrorResponse),
    )
)]
pub async fn me(State(state): State<AppState>, auth: AuthUser) -> ApiResult<Json<User>> {
    let user = users::find_by_id(&state.pool, auth.user_id)
        .await?
        .ok_or(ApiError::NotFound("user"))?;
    Ok(Json(user.into()))
}

/// Change the display name or email address.
#[utoipa::path(
    patch, path = "/api/v1/auth/me", tag = "Authentication",
    security(("bearer_auth" = [])),
    request_body = UpdateProfileRequest,
    responses(
        (status = 200, description = "Updated user", body = User),
        (status = 401, description = "Not signed in", body = ErrorResponse),
        (status = 409, description = "Email already in use", body = ErrorResponse),
        (status = 422, description = "Invalid fields", body = ErrorResponse),
    )
)]
pub async fn update_me(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiJson(body): ApiJson<UpdateProfileRequest>,
) -> ApiResult<Json<User>> {
    body.validate()?;
    let email = body.email.as_deref().map(normalize_email);
    let display_name = body.display_name.as_deref().map(str::trim);
    if let Some(email) = &email
        && let Some(existing) = users::find_by_email(&state.pool, email).await?
        && existing.id != auth.user_id
    {
        return Err(ApiError::Conflict(
            "This email address is already in use.".into(),
        ));
    }
    let user =
        users::update_profile(&state.pool, auth.user_id, display_name, email.as_deref()).await?;
    Ok(Json(user.into()))
}

/// Change the password. Every other session is signed out.
#[utoipa::path(
    post, path = "/api/v1/auth/change-password", tag = "Authentication",
    security(("bearer_auth" = [])),
    request_body = ChangePasswordRequest,
    responses(
        (status = 204, description = "Password changed"),
        (status = 401, description = "Not signed in", body = ErrorResponse),
        (status = 422, description = "Wrong current password or weak new password", body = ErrorResponse),
    )
)]
pub async fn change_password(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiJson(body): ApiJson<ChangePasswordRequest>,
) -> ApiResult<StatusCode> {
    body.validate()?;
    let user = users::find_by_id(&state.pool, auth.user_id)
        .await?
        .ok_or(ApiError::NotFound("user"))?;
    if body.current_password.chars().count() > MAX_PASSWORD_LEN
        || !verify_password(body.current_password, user.password_hash).await?
    {
        return Err(ApiError::field("current_password", "is incorrect"));
    }
    let hash = hash_password(body.new_password).await?;
    let mut tx = state.pool.begin().await?;
    users::set_password(&mut *tx, auth.user_id, &hash).await?;
    let revoked =
        users::revoke_user_sessions(&mut *tx, auth.user_id, Some(auth.session_id)).await?;
    tx.commit().await?;
    tracing::info!(user_id = %auth.user_id, revoked_sessions = revoked, "password changed");
    Ok(StatusCode::NO_CONTENT)
}
