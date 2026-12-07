//! Subtasks.

use chrono::{DateTime, Utc};
use softfern_tasks_shared::Subtask;
use sqlx::{FromRow, PgExecutor};
use uuid::Uuid;

#[derive(Debug, FromRow)]
pub struct SubtaskRow {
    pub id: Uuid,
    pub task_id: Uuid,
    pub title: String,
    pub completed: bool,
    pub position: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<SubtaskRow> for Subtask {
    fn from(row: SubtaskRow) -> Self {
        Self {
            id: row.id,
            task_id: row.task_id,
            title: row.title,
            completed: row.completed,
            position: row.position,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

const RETURNING: &str = "RETURNING id, task_id, title, completed, position, created_at, updated_at";

pub async fn list<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    task_id: Uuid,
) -> sqlx::Result<Vec<Subtask>> {
    let rows = sqlx::query_as::<_, SubtaskRow>(
        "SELECT id, task_id, title, completed, position, created_at, updated_at
         FROM subtasks WHERE user_id = $1 AND task_id = $2 ORDER BY position, created_at",
    )
    .bind(user_id)
    .bind(task_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn create<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    task_id: Uuid,
    id: Uuid,
    title: &str,
    completed: bool,
    position: Option<i32>,
) -> sqlx::Result<Subtask> {
    let sql = format!(
        "INSERT INTO subtasks (id, task_id, user_id, title, completed, position)
         VALUES ($1, $2, $3, $4, $5,
                 COALESCE($6, (SELECT COALESCE(MAX(position) + 1, 0) FROM subtasks WHERE task_id = $2)))
         {RETURNING}"
    );
    let row = sqlx::query_as::<_, SubtaskRow>(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .bind(task_id)
        .bind(user_id)
        .bind(title.trim())
        .bind(completed)
        .bind(position)
        .fetch_one(db)
        .await?;
    Ok(row.into())
}

pub async fn update<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    id: Uuid,
    title: Option<&str>,
    completed: Option<bool>,
    position: Option<i32>,
) -> sqlx::Result<Option<Subtask>> {
    let sql = format!(
        "UPDATE subtasks SET title = COALESCE($3, title), completed = COALESCE($4, completed),
                position = COALESCE($5, position), updated_at = now()
         WHERE user_id = $1 AND id = $2 {RETURNING}"
    );
    let row = sqlx::query_as::<_, SubtaskRow>(sqlx::AssertSqlSafe(sql))
        .bind(user_id)
        .bind(id)
        .bind(title.map(str::trim))
        .bind(completed)
        .bind(position)
        .fetch_optional(db)
        .await?;
    Ok(row.map(Into::into))
}

/// Deletes a subtask and returns the id of its task.
pub async fn delete<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar("DELETE FROM subtasks WHERE user_id = $1 AND id = $2 RETURNING task_id")
        .bind(user_id)
        .bind(id)
        .fetch_optional(db)
        .await
}
