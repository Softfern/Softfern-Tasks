//! `/api/v1/projects`.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use softfern_tasks_shared::api::{
    CreateProjectRequest, ErrorResponse, ProjectResponse, UpdateProjectRequest,
};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::extract::{ApiJson, ApiPath};
use crate::state::AppState;
use crate::store::projects;

/// List all projects with task progress.
#[utoipa::path(
    get, path = "/api/v1/projects", tag = "Projects",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Projects ordered by name", body = Vec<ProjectResponse>),
        (status = 401, description = "Not signed in", body = ErrorResponse),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    auth: AuthUser,
) -> ApiResult<Json<Vec<ProjectResponse>>> {
    Ok(Json(projects::list(&state.pool, auth.user_id).await?))
}

/// Create a project.
#[utoipa::path(
    post, path = "/api/v1/projects", tag = "Projects",
    security(("bearer_auth" = [])),
    request_body = CreateProjectRequest,
    responses(
        (status = 201, description = "Project created", body = ProjectResponse),
        (status = 401, description = "Not signed in", body = ErrorResponse),
        (status = 409, description = "The id is already in use", body = ErrorResponse),
        (status = 422, description = "Invalid fields", body = ErrorResponse),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiJson(body): ApiJson<CreateProjectRequest>,
) -> ApiResult<(StatusCode, Json<ProjectResponse>)> {
    body.validate()?;
    let id = body.id.unwrap_or_else(Uuid::new_v4);
    projects::create(
        &state.pool,
        auth.user_id,
        id,
        body.name.trim(),
        &body.description,
        body.color.as_deref(),
    )
    .await?;
    let project = projects::get(&state.pool, auth.user_id, id)
        .await?
        .ok_or(ApiError::NotFound("project"))?;
    Ok((StatusCode::CREATED, Json(project)))
}

/// Get one project.
#[utoipa::path(
    get, path = "/api/v1/projects/{id}", tag = "Projects",
    security(("bearer_auth" = [])),
    params(("id" = Uuid, Path, description = "Project id")),
    responses(
        (status = 200, description = "The project", body = ProjectResponse),
        (status = 404, description = "No such project", body = ErrorResponse),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<ProjectResponse>> {
    projects::get(&state.pool, auth.user_id, id)
        .await?
        .map(Json)
        .ok_or(ApiError::NotFound("project"))
}

/// Update a project. Omitted fields are unchanged.
#[utoipa::path(
    patch, path = "/api/v1/projects/{id}", tag = "Projects",
    security(("bearer_auth" = [])),
    params(("id" = Uuid, Path, description = "Project id")),
    request_body = UpdateProjectRequest,
    responses(
        (status = 200, description = "Updated project", body = ProjectResponse),
        (status = 404, description = "No such project", body = ErrorResponse),
        (status = 422, description = "Invalid fields", body = ErrorResponse),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<UpdateProjectRequest>,
) -> ApiResult<Json<ProjectResponse>> {
    body.validate()?;
    let found = projects::update(
        &state.pool,
        auth.user_id,
        id,
        body.name.as_deref().map(str::trim),
        body.description.as_deref(),
        body.color.as_deref(),
    )
    .await?;
    if !found {
        return Err(ApiError::NotFound("project"));
    }
    get(State(state), auth, ApiPath(id)).await
}

/// Delete a project. Its tasks are kept and move to the Inbox.
#[utoipa::path(
    delete, path = "/api/v1/projects/{id}", tag = "Projects",
    security(("bearer_auth" = [])),
    params(("id" = Uuid, Path, description = "Project id")),
    responses(
        (status = 204, description = "Project deleted"),
        (status = 404, description = "No such project", body = ErrorResponse),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let mut tx = state.pool.begin().await?;
    projects::touch_tasks(&mut *tx, auth.user_id, id).await?;
    if !projects::delete(&mut *tx, auth.user_id, id).await? {
        return Err(ApiError::NotFound("project"));
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
