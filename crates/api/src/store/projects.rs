//! Projects.

use chrono::{DateTime, Utc};
use softfern_tasks_shared::api::ProjectResponse;
use softfern_tasks_shared::validation::DEFAULT_PROJECT_COLOR;
use sqlx::{FromRow, PgExecutor};
use uuid::Uuid;

#[derive(Debug, FromRow)]
struct ProjectRow {
    id: Uuid,
    name: String,
    description: String,
    color: String,
    task_count: i64,
    completed_task_count: i64,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<ProjectRow> for ProjectResponse {
    fn from(row: ProjectRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            description: row.description,
            color: row.color,
            task_count: row.task_count,
            completed_task_count: row.completed_task_count,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

const SELECT: &str = "SELECT p.id, p.name, p.description, p.color, p.created_at, p.updated_at,
        COUNT(t.id) FILTER (WHERE t.status <> 'cancelled') AS task_count,
        COUNT(t.id) FILTER (WHERE t.status = 'completed') AS completed_task_count
     FROM projects p LEFT JOIN tasks t ON t.project_id = p.id AND t.user_id = p.user_id";

pub async fn list<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
) -> sqlx::Result<Vec<ProjectResponse>> {
    let sql =
        format!("{SELECT} WHERE p.user_id = $1 GROUP BY p.id ORDER BY lower(p.name), p.created_at");
    let rows = sqlx::query_as::<_, ProjectRow>(sqlx::AssertSqlSafe(sql))
        .bind(user_id)
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn get<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<ProjectResponse>> {
    let sql = format!("{SELECT} WHERE p.user_id = $1 AND p.id = $2 GROUP BY p.id");
    let row = sqlx::query_as::<_, ProjectRow>(sqlx::AssertSqlSafe(sql))
        .bind(user_id)
        .bind(id)
        .fetch_optional(db)
        .await?;
    Ok(row.map(Into::into))
}

pub async fn create<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    id: Uuid,
    name: &str,
    description: &str,
    color: Option<&str>,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO projects (id, user_id, name, description, color) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(user_id)
    .bind(name)
    .bind(description)
    .bind(color.unwrap_or(DEFAULT_PROJECT_COLOR))
    .execute(db)
    .await?;
    Ok(())
}

/// Applies a partial update. Returns `false` if the project does not exist.
pub async fn update<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    id: Uuid,
    name: Option<&str>,
    description: Option<&str>,
    color: Option<&str>,
) -> sqlx::Result<bool> {
    let result = sqlx::query(
        "UPDATE projects SET name = COALESCE($3, name), description = COALESCE($4, description),
                color = COALESCE($5, color), updated_at = now()
         WHERE user_id = $1 AND id = $2",
    )
    .bind(user_id)
    .bind(id)
    .bind(name)
    .bind(description)
    .bind(color)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Deletes a project; its tasks move to the Inbox. Returns `false` if missing.
pub async fn delete<'e>(db: impl PgExecutor<'e>, user_id: Uuid, id: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query("DELETE FROM projects WHERE user_id = $1 AND id = $2")
        .bind(user_id)
        .bind(id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// Bumps `updated_at` of tasks that will lose their project, so offline
/// clients notice the change.
pub async fn touch_tasks<'e>(db: impl PgExecutor<'e>, user_id: Uuid, id: Uuid) -> sqlx::Result<()> {
    sqlx::query("UPDATE tasks SET updated_at = now() WHERE user_id = $1 AND project_id = $2")
        .bind(user_id)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}
