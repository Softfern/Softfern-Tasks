//! Subtask endpoints.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use softfern_tasks_shared::Subtask;
use softfern_tasks_shared::api::{CreateSubtaskRequest, ErrorResponse, UpdateSubtaskRequest};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::extract::{ApiJson, ApiPath};
use crate::state::AppState;
use crate::store::{subtasks, tasks};

/// List the subtasks of a task in display order.
#[utoipa::path(
    get, path = "/api/v1/tasks/{id}/subtasks", tag = "Subtasks",
    security(("bearer_auth" = [])),
    params(("id" = Uuid, Path, description = "Task id")),
    responses(
        (status = 200, description = "Subtasks", body = Vec<Subtask>),
        (status = 404, description = "No such task", body = ErrorResponse),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath(task_id): ApiPath<Uuid>,
) -> ApiResult<Json<Vec<Subtask>>> {
    if tasks::find_row(&state.pool, auth.user_id, task_id, false)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound("task"));
    }
    Ok(Json(
        subtasks::list(&state.pool, auth.user_id, task_id).await?,
    ))
}

/// Add a subtask to a task.
#[utoipa::path(
    post, path = "/api/v1/tasks/{id}/subtasks", tag = "Subtasks",
    security(("bearer_auth" = [])),
    params(("id" = Uuid, Path, description = "Task id")),
    request_body = CreateSubtaskRequest,
    responses(
        (status = 201, description = "Subtask created", body = Subtask),
        (status = 404, description = "No such task", body = ErrorResponse),
        (status = 409, description = "The id is already in use", body = ErrorResponse),
        (status = 422, description = "Invalid fields", body = ErrorResponse),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath(task_id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<CreateSubtaskRequest>,
) -> ApiResult<(StatusCode, Json<Subtask>)> {
    body.validate()?;
    let mut tx = state.pool.begin().await?;
    if tasks::find_row(&mut *tx, auth.user_id, task_id, true)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound("task"));
    }
    let id = body.id.unwrap_or_else(Uuid::new_v4);
    let subtask = subtasks::create(
        &mut *tx,
        auth.user_id,
        task_id,
        id,
        &body.title,
        body.completed,
        body.position,
    )
    .await?;
    tasks::touch(&mut *tx, auth.user_id, task_id).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(subtask)))
}

async fn apply(
    state: AppState,
    auth: AuthUser,
    id: Uuid,
    body: UpdateSubtaskRequest,
) -> ApiResult<Json<Subtask>> {
    body.validate()?;
    let mut tx = state.pool.begin().await?;
    let subtask = subtasks::update(
        &mut *tx,
        auth.user_id,
        id,
        body.title.as_deref(),
        body.completed,
        body.position,
    )
    .await?
    .ok_or(ApiError::NotFound("subtask"))?;
    tasks::touch(&mut *tx, auth.user_id, subtask.task_id).await?;
    tx.commit().await?;
    Ok(Json(subtask))
}

/// Update a subtask.
#[utoipa::path(
    patch, path = "/api/v1/subtasks/{id}", tag = "Subtasks",
    security(("bearer_auth" = [])),
    params(("id" = Uuid, Path, description = "Subtask id")),
    request_body = UpdateSubtaskRequest,
    responses(
        (status = 200, description = "Updated subtask", body = Subtask),
        (status = 404, description = "No such subtask", body = ErrorResponse),
        (status = 422, description = "Invalid fields", body = ErrorResponse),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<UpdateSubtaskRequest>,
) -> ApiResult<Json<Subtask>> {
    apply(state, auth, id, body).await
}

/// Mark a subtask completed.
#[utoipa::path(
    post, path = "/api/v1/subtasks/{id}/complete", tag = "Subtasks",
    security(("bearer_auth" = [])),
    params(("id" = Uuid, Path, description = "Subtask id")),
    responses(
        (status = 200, description = "Completed subtask", body = Subtask),
        (status = 404, description = "No such subtask", body = ErrorResponse),
    )
)]
pub async fn complete(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<Subtask>> {
    apply(
        state,
        auth,
        id,
        UpdateSubtaskRequest {
            completed: Some(true),
            ..UpdateSubtaskRequest::default()
        },
    )
    .await
}

/// Delete a subtask.
#[utoipa::path(
    delete, path = "/api/v1/subtasks/{id}", tag = "Subtasks",
    security(("bearer_auth" = [])),
    params(("id" = Uuid, Path, description = "Subtask id")),
    responses(
        (status = 204, description = "Subtask deleted"),
        (status = 404, description = "No such subtask", body = ErrorResponse),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let mut tx = state.pool.begin().await?;
    let task_id = subtasks::delete(&mut *tx, auth.user_id, id)
        .await?
        .ok_or(ApiError::NotFound("subtask"))?;
    tasks::touch(&mut *tx, auth.user_id, task_id).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
