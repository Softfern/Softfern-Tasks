//! `/api/v1/tasks`.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use softfern_tasks_shared::api::{
    CreateTaskRequest, ErrorResponse, TaskResponse, UpdateTaskRequest,
};
use softfern_tasks_shared::validation::check_due;
use softfern_tasks_shared::{
    DueFilter, Priority, ProjectFilter, SortOrder, StatusFilter, TaskQuery, TaskSort, TaskStatus,
    ValidationErrors,
};
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::extract::{ApiJson, ApiPath, ApiQuery};
use crate::state::AppState;
use crate::store::tags;
use crate::store::tasks::{self, TaskValues};

/// Default page size.
pub const DEFAULT_PER_PAGE: u32 = 50;
/// Largest accepted page size.
pub const MAX_PER_PAGE: u32 = 200;

/// Query parameters of `GET /tasks`.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TaskListParams {
    /// Case-insensitive text matched against title and description.
    #[param(example = "report")]
    pub search: Option<String>,
    /// `todo`, `in_progress`, `completed`, `cancelled`, `open` (todo and in progress), or `any`.
    #[param(example = "open")]
    pub status: Option<String>,
    /// `low`, `normal`, `high`, or `urgent`.
    pub priority: Option<String>,
    /// A project id, or `none` for tasks without a project.
    pub project_id: Option<String>,
    /// Comma-separated tag ids; matching tasks carry all of them.
    pub tags: Option<String>,
    /// `overdue`, `today`, `upcoming`, `none`, or `any`.
    pub due: Option<String>,
    /// Only tasks due on or after this date.
    pub due_after: Option<NaiveDate>,
    /// Only tasks due on or before this date.
    pub due_before: Option<NaiveDate>,
    /// The client's local date used by `due`; defaults to today in UTC.
    pub today: Option<NaiveDate>,
    /// Days ahead included by `due=upcoming` (1–365, default 7).
    pub upcoming_days: Option<u32>,
    /// `created_at` (default), `updated_at`, `due_date`, `priority`, or `title`.
    pub sort: Option<String>,
    /// `asc` or `desc`; defaults to the natural order of the sort field.
    pub order: Option<String>,
    /// Page number, starting at 1.
    pub page: Option<u32>,
    /// Items per page (1–200, default 50).
    pub per_page: Option<u32>,
}

/// A page of tasks.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct TaskPage {
    /// Tasks on this page.
    pub items: Vec<TaskResponse>,
    /// The current page, starting at 1.
    pub page: u32,
    /// The page size.
    pub per_page: u32,
    /// Matching tasks across all pages.
    pub total: i64,
    /// Number of pages.
    pub total_pages: i64,
}

/// A validated task query.
#[derive(Debug, Clone)]
pub struct ParsedQuery {
    /// Filters and sorting.
    pub query: TaskQuery,
    /// Reference date for relative due filters.
    pub today: NaiveDate,
    /// Page number, starting at 1.
    pub page: u32,
    /// Page size.
    pub per_page: u32,
}

impl TaskListParams {
    /// Validates and converts the raw parameters.
    pub fn parse(&self) -> Result<ParsedQuery, ValidationErrors> {
        let mut errors = ValidationErrors::default();
        let mut query = TaskQuery {
            search: self.search.clone(),
            ..TaskQuery::default()
        };

        if let Some(status) = &self.status {
            match status.parse::<StatusFilter>() {
                Ok(filter) => query.status = filter,
                Err(_) => errors.add(
                    "status",
                    "must be todo, in_progress, completed, cancelled, open, or any",
                ),
            }
        }
        if let Some(priority) = &self.priority {
            match priority.parse::<Priority>() {
                Ok(value) => query.priority = Some(value),
                Err(_) => errors.add("priority", "must be low, normal, high, or urgent"),
            }
        }
        if let Some(project) = &self.project_id {
            match project.parse::<ProjectFilter>() {
                Ok(filter) => query.project = filter,
                Err(_) => errors.add("project_id", "must be a project id or none"),
            }
        }
        if let Some(tags) = &self.tags {
            for part in tags
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
            {
                match Uuid::parse_str(part) {
                    Ok(id) if !query.tag_ids.contains(&id) => query.tag_ids.push(id),
                    Ok(_) => {}
                    Err(_) => {
                        errors.add("tags", "must be a comma-separated list of tag ids");
                        break;
                    }
                }
            }
        }
        let days = self.upcoming_days.unwrap_or(DueFilter::UPCOMING_DAYS);
        if !(1..=365).contains(&days) {
            errors.add("upcoming_days", "must be between 1 and 365");
        }
        let range = self.due_after.is_some() || self.due_before.is_some();
        query.due = match self.due.as_deref().map(str::trim) {
            None | Some("" | "any") if range => {
                if let (Some(from), Some(to)) = (self.due_after, self.due_before)
                    && from > to
                {
                    errors.add("due_after", "must not be later than due_before");
                }
                DueFilter::Range {
                    from: self.due_after,
                    to: self.due_before,
                }
            }
            None | Some("" | "any") => DueFilter::Any,
            Some(_) if range => {
                errors.add("due", "cannot be combined with due_after or due_before");
                DueFilter::Any
            }
            Some("overdue") => DueFilter::Overdue,
            Some("today") => DueFilter::Today,
            Some("upcoming") => DueFilter::Upcoming { days },
            Some("none") => DueFilter::NoDate,
            Some(_) => {
                errors.add("due", "must be overdue, today, upcoming, none, or any");
                DueFilter::Any
            }
        };
        if let Some(sort) = &self.sort {
            match sort.parse::<TaskSort>() {
                Ok(value) => query.sort = value,
                Err(_) => errors.add(
                    "sort",
                    "must be created_at, updated_at, due_date, priority, or title",
                ),
            }
        }
        query.order = query.sort.natural_order();
        if let Some(order) = &self.order {
            match order.parse::<SortOrder>() {
                Ok(value) => query.order = value,
                Err(_) => errors.add("order", "must be asc or desc"),
            }
        }
        let page = self.page.unwrap_or(1);
        if page == 0 {
            errors.add("page", "must be at least 1");
        }
        let per_page = self.per_page.unwrap_or(DEFAULT_PER_PAGE);
        if !(1..=MAX_PER_PAGE).contains(&per_page) {
            errors.add("per_page", format!("must be between 1 and {MAX_PER_PAGE}"));
        }
        errors.finish()?;
        Ok(ParsedQuery {
            query,
            today: self.today.unwrap_or_else(|| Utc::now().date_naive()),
            page,
            per_page,
        })
    }
}

async fn check_references(
    conn: &mut PgConnection,
    user_id: Uuid,
    project_id: Option<Uuid>,
    tag_ids: Option<&[Uuid]>,
) -> ApiResult<()> {
    if let Some(project_id) = project_id
        && !tasks::project_exists(&mut *conn, user_id, project_id).await?
    {
        return Err(ApiError::field(
            "project_id",
            "does not refer to one of your projects",
        ));
    }
    if let Some(tag_ids) = tag_ids {
        let mut unique = tag_ids.to_vec();
        unique.sort_unstable();
        unique.dedup();
        let owned = tags::count_owned(&mut *conn, user_id, &unique).await?;
        if usize::try_from(owned).unwrap_or(0) != unique.len() {
            return Err(ApiError::field(
                "tag_ids",
                "contains a tag that is not one of yours",
            ));
        }
    }
    Ok(())
}

async fn load(conn: &mut PgConnection, user_id: Uuid, id: Uuid) -> ApiResult<TaskResponse> {
    tasks::get(conn, user_id, id)
        .await?
        .ok_or(ApiError::NotFound("task"))
}

/// Search, filter, sort, and paginate tasks.
#[utoipa::path(
    get, path = "/api/v1/tasks", tag = "Tasks",
    security(("bearer_auth" = [])),
    params(TaskListParams),
    responses(
        (status = 200, description = "A page of tasks", body = TaskPage),
        (status = 401, description = "Not signed in", body = ErrorResponse),
        (status = 422, description = "Invalid query parameters", body = ErrorResponse),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiQuery(params): ApiQuery<TaskListParams>,
) -> ApiResult<Json<TaskPage>> {
    let parsed = params.parse()?;
    let limit = i64::from(parsed.per_page);
    let offset = i64::from(parsed.page - 1) * limit;
    let mut conn = state.pool.acquire().await?;
    let (items, total) = tasks::list(
        &mut conn,
        auth.user_id,
        &parsed.query,
        parsed.today,
        limit,
        offset,
    )
    .await?;
    Ok(Json(TaskPage {
        items,
        page: parsed.page,
        per_page: parsed.per_page,
        total,
        total_pages: (total + limit - 1) / limit,
    }))
}

/// Create a task.
#[utoipa::path(
    post, path = "/api/v1/tasks", tag = "Tasks",
    security(("bearer_auth" = [])),
    request_body(content = CreateTaskRequest, example = json!({
        "title": "Draft quarterly report",
        "description": "Include the new churn figures.",
        "due_date": "2026-12-18",
        "due_time": "17:00:00",
        "priority": "high",
        "tag_ids": []
    })),
    responses(
        (status = 201, description = "Task created", body = TaskResponse),
        (status = 401, description = "Not signed in", body = ErrorResponse),
        (status = 409, description = "The id is already in use", body = ErrorResponse),
        (status = 422, description = "Invalid fields or unknown project/tags", body = ErrorResponse),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiJson(body): ApiJson<CreateTaskRequest>,
) -> ApiResult<(StatusCode, Json<TaskResponse>)> {
    body.validate()?;
    let id = body.id.unwrap_or_else(Uuid::new_v4);
    let mut tx = state.pool.begin().await?;
    check_references(&mut tx, auth.user_id, body.project_id, Some(&body.tag_ids)).await?;
    let values = TaskValues {
        title: body.title,
        description: body.description,
        due_date: body.due_date,
        due_time: body.due_time,
        priority: body.priority,
        status: body.status,
        project_id: body.project_id,
    };
    tasks::insert(&mut *tx, auth.user_id, id, &values).await?;
    tags::replace_task_tags(&mut tx, auth.user_id, id, &body.tag_ids).await?;
    let task = load(&mut tx, auth.user_id, id).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(task)))
}

/// Get one task with its tags and subtasks.
#[utoipa::path(
    get, path = "/api/v1/tasks/{id}", tag = "Tasks",
    security(("bearer_auth" = [])),
    params(("id" = Uuid, Path, description = "Task id")),
    responses(
        (status = 200, description = "The task", body = TaskResponse),
        (status = 404, description = "No such task", body = ErrorResponse),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<TaskResponse>> {
    let mut conn = state.pool.acquire().await?;
    Ok(Json(load(&mut conn, auth.user_id, id).await?))
}

/// Update a task. Omitted fields are unchanged; `null` clears nullable fields.
#[utoipa::path(
    patch, path = "/api/v1/tasks/{id}", tag = "Tasks",
    security(("bearer_auth" = [])),
    params(("id" = Uuid, Path, description = "Task id")),
    request_body(content = UpdateTaskRequest, example = json!({
        "status": "in_progress",
        "due_date": null,
        "tag_ids": []
    })),
    responses(
        (status = 200, description = "Updated task", body = TaskResponse),
        (status = 404, description = "No such task", body = ErrorResponse),
        (status = 422, description = "Invalid fields or unknown project/tags", body = ErrorResponse),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<UpdateTaskRequest>,
) -> ApiResult<Json<TaskResponse>> {
    body.validate()?;
    let mut tx = state.pool.begin().await?;
    let current = tasks::find_row(&mut *tx, auth.user_id, id, true)
        .await?
        .ok_or(ApiError::NotFound("task"))?;
    let mut values = TaskValues {
        priority: current.priority(),
        status: current.status(),
        title: current.title,
        description: current.description,
        due_date: current.due_date,
        due_time: current.due_time,
        project_id: current.project_id,
    };
    if let Some(title) = body.title {
        values.title = title;
    }
    if let Some(description) = body.description {
        values.description = description;
    }
    if let Some(due_date) = body.due_date {
        values.due_date = due_date;
        if due_date.is_none() && body.due_time.is_none() {
            values.due_time = None;
        }
    }
    if let Some(due_time) = body.due_time {
        values.due_time = due_time;
    }
    if let Some(priority) = body.priority {
        values.priority = priority;
    }
    if let Some(status) = body.status {
        values.status = status;
    }
    if let Some(project_id) = body.project_id {
        values.project_id = project_id;
    }
    let mut errors = ValidationErrors::default();
    check_due(&mut errors, values.due_date, values.due_time);
    errors.finish()?;

    let new_project = body
        .project_id
        .flatten()
        .filter(|project| Some(*project) != current.project_id);
    check_references(&mut tx, auth.user_id, new_project, body.tag_ids.as_deref()).await?;
    tasks::write(&mut *tx, auth.user_id, id, &values).await?;
    if let Some(tag_ids) = &body.tag_ids {
        tags::replace_task_tags(&mut tx, auth.user_id, id, tag_ids).await?;
    }
    let task = load(&mut tx, auth.user_id, id).await?;
    tx.commit().await?;
    Ok(Json(task))
}

/// Delete a task with its subtasks.
#[utoipa::path(
    delete, path = "/api/v1/tasks/{id}", tag = "Tasks",
    security(("bearer_auth" = [])),
    params(("id" = Uuid, Path, description = "Task id")),
    responses(
        (status = 204, description = "Task deleted"),
        (status = 404, description = "No such task", body = ErrorResponse),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    if tasks::delete(&state.pool, auth.user_id, id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound("task"))
    }
}

async fn change_status(
    state: AppState,
    auth: AuthUser,
    id: Uuid,
    status: TaskStatus,
) -> ApiResult<Json<TaskResponse>> {
    let mut conn = state.pool.acquire().await?;
    if !tasks::set_status(&mut *conn, auth.user_id, id, status).await? {
        return Err(ApiError::NotFound("task"));
    }
    Ok(Json(load(&mut conn, auth.user_id, id).await?))
}

/// Mark a task completed. Completing a completed task keeps its completion time.
#[utoipa::path(
    post, path = "/api/v1/tasks/{id}/complete", tag = "Tasks",
    security(("bearer_auth" = [])),
    params(("id" = Uuid, Path, description = "Task id")),
    responses(
        (status = 200, description = "Completed task", body = TaskResponse),
        (status = 404, description = "No such task", body = ErrorResponse),
    )
)]
pub async fn complete(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<TaskResponse>> {
    change_status(state, auth, id, TaskStatus::Completed).await
}

/// Reopen a completed or cancelled task as `todo`.
#[utoipa::path(
    post, path = "/api/v1/tasks/{id}/restore", tag = "Tasks",
    security(("bearer_auth" = [])),
    params(("id" = Uuid, Path, description = "Task id")),
    responses(
        (status = 200, description = "Reopened task", body = TaskResponse),
        (status = 404, description = "No such task", body = ErrorResponse),
    )
)]
pub async fn restore(
    State(state): State<AppState>,
    auth: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<TaskResponse>> {
    change_status(state, auth, id, TaskStatus::Todo).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_filters_and_defaults() {
        let tag = Uuid::new_v4();
        let params = TaskListParams {
            status: Some("open".into()),
            priority: Some("urgent".into()),
            project_id: Some("none".into()),
            tags: Some(format!("{tag}, {tag}")),
            due: Some("upcoming".into()),
            upcoming_days: Some(14),
            sort: Some("due_date".into()),
            ..TaskListParams::default()
        };
        let parsed = params.parse().unwrap();
        assert_eq!(parsed.query.status, StatusFilter::Open);
        assert_eq!(parsed.query.priority, Some(Priority::Urgent));
        assert_eq!(parsed.query.project, ProjectFilter::NoProject);
        assert_eq!(parsed.query.tag_ids, vec![tag]);
        assert_eq!(parsed.query.due, DueFilter::Upcoming { days: 14 });
        assert_eq!(
            parsed.query.order,
            SortOrder::Asc,
            "due dates sort ascending by default"
        );
        assert_eq!((parsed.page, parsed.per_page), (1, DEFAULT_PER_PAGE));
    }

    #[test]
    fn date_range_and_invalid_values() {
        let from = NaiveDate::from_ymd_opt(2026, 1, 1);
        let to = NaiveDate::from_ymd_opt(2026, 1, 31);
        let range = TaskListParams {
            due_after: from,
            due_before: to,
            ..TaskListParams::default()
        };
        assert_eq!(
            range.parse().unwrap().query.due,
            DueFilter::Range { from, to }
        );

        let invalid = TaskListParams {
            status: Some("done".into()),
            sort: Some("color".into()),
            per_page: Some(500),
            page: Some(0),
            due: Some("today".into()),
            due_after: from,
            tags: Some("nope".into()),
            ..TaskListParams::default()
        };
        let errors = invalid.parse().unwrap_err();
        for field in ["status", "sort", "per_page", "page", "due", "tags"] {
            assert!(errors.has(field), "{field} should be rejected");
        }
    }
}
