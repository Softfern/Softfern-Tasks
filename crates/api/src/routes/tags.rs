//! `/api/v1/tags` and tag assignment on tasks.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use softfern_tasks_shared::Tag;
use softfern_tasks_shared::api::{CreateTagRequest, ErrorResponse, UpdateTagRequest};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::extract::{ApiJson, ApiPath};
use crate::state::AppState;
use crate::store::{tags, tasks};

const DUPLICATE: &str = "A tag with this name already exists.";

fn duplicate_name(error: sqlx::Error) -> ApiError {
    match ApiError::from(error) {
        ApiError::Conflict(_) => ApiError::Conflict(DUPLICATE.into()),
        other => other,
    }
}

/// List all tags.
#[utoipa::path(
    get, path = "/api/v1/tags", tag = "Tags",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Tags ordered by name", body = Vec<Tag>),
        (status = 401, description = "Not signed in", body = ErrorResponse),
    )
)]
pub async fn list(State(state): State<AppState>, auth: AuthUser) -> ApiResult<Json<Vec<Tag>>> {
    Ok(Json(tags::list(&state.pool, auth.user_id).await?))
}

/// Create a tag. Names are unique per user, ignoring case.
#[utoipa::path(
    post, path = "/api/v1/tags", tag = "Tags",
    security(("bearer_auth" = [])),
    request_body = CreateTagRequest,
    responses(
        (status = 201, description = "Tag created", body = Tag),
        (status = 409, description = "Duplicate name or id", body = ErrorResponse),
        (status = 422, description = "Invalid fields", body = ErrorResponse),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiJson(body): ApiJson<CreateTagRequest>,
) -> ApiResult<(StatusCode, Json<Tag>)> {
    body.validate()?;
    let id = body.id.unwrap_or_else(Uuid::new_v4);
    let tag = tags::create(
        &state.pool,
        auth.user_id,
        id,
        body.name.trim(),
        body.color.as_deref(),
    )
    .await
    .map_err(duplicate_name)?;
    Ok((StatusCode::CREATED, Json(tag)))
}

/// Rename or recolor a tag.
#[utoipa::path(
    patch, path = "/api/v1/tags/{id}", tag = "Tags",
    security(("bearer_auth" = [])),
    params(("id" = Uuid, Path, description = "Tag id")),
    request_body = UpdateTagRequest,
    responses(
        (status = 200, description = "Updated tag", body = Tag),
        (status = 404, description = "No such tag", body = ErrorResponse),
        (status = 409, description = "Duplicate name", body = ErrorResponse),
        (status = 422, description = "Invalid fields", body = ErrorResponse),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<UpdateTagRequest>,
) -> ApiResult<Json<Tag>> {
    body.validate()?;
    let mut tx = state.pool.begin().await?;
    tags::touch_tagged_tasks(&mut *tx, auth.user_id, id).await?;
    let tag = tags::update(
        &mut *tx,
        auth.user_id,
        id,
        body.name.as_deref().map(str::trim),
        body.color.as_deref(),
    )
    .await
    .map_err(duplicate_name)?
    .ok_or(ApiError::NotFound("tag"))?;
    tx.commit().await?;
    Ok(Json(tag))
}

/// Delete a tag and remove it from every task.
#[utoipa::path(
    delete, path = "/api/v1/tags/{id}", tag = "Tags",
    security(("bearer_auth" = [])),
    params(("id" = Uuid, Path, description = "Tag id")),
    responses(
        (status = 204, description = "Tag deleted"),
        (status = 404, description = "No such tag", body = ErrorResponse),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let mut tx = state.pool.begin().await?;
    tags::touch_tagged_tasks(&mut *tx, auth.user_id, id).await?;
    if !tags::delete(&mut *tx, auth.user_id, id).await? {
        return Err(ApiError::NotFound("tag"));
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Assign a tag to a task. Assigning an already assigned tag succeeds.
#[utoipa::path(
    put, path = "/api/v1/tasks/{id}/tags/{tag_id}", tag = "Tags",
    security(("bearer_auth" = [])),
    params(
        ("id" = Uuid, Path, description = "Task id"),
        ("tag_id" = Uuid, Path, description = "Tag id"),
    ),
    responses(
        (status = 204, description = "Tag assigned"),
        (status = 404, description = "No such task or tag", body = ErrorResponse),
    )
)]
pub async fn assign(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath((task_id, tag_id)): ApiPath<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let mut tx = state.pool.begin().await?;
    if tasks::find_row(&mut *tx, auth.user_id, task_id, true)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound("task"));
    }
    if tags::get(&mut *tx, auth.user_id, tag_id).await?.is_none() {
        return Err(ApiError::NotFound("tag"));
    }
    tags::attach(&mut *tx, auth.user_id, task_id, tag_id).await?;
    tasks::touch(&mut *tx, auth.user_id, task_id).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Remove a tag from a task.
#[utoipa::path(
    delete, path = "/api/v1/tasks/{id}/tags/{tag_id}", tag = "Tags",
    security(("bearer_auth" = [])),
    params(
        ("id" = Uuid, Path, description = "Task id"),
        ("tag_id" = Uuid, Path, description = "Tag id"),
    ),
    responses(
        (status = 204, description = "Tag removed"),
        (status = 404, description = "The task does not carry this tag", body = ErrorResponse),
    )
)]
pub async fn unassign(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath((task_id, tag_id)): ApiPath<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let mut tx = state.pool.begin().await?;
    if !tags::detach(&mut *tx, auth.user_id, task_id, tag_id).await? {
        return Err(ApiError::NotFound("tag assignment"));
    }
    tasks::touch(&mut *tx, auth.user_id, task_id).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
