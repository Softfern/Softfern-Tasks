//! Tags and task-tag links.

use chrono::{DateTime, Utc};
use softfern_tasks_shared::Tag;
use softfern_tasks_shared::validation::DEFAULT_TAG_COLOR;
use sqlx::{FromRow, PgExecutor};
use uuid::Uuid;

#[derive(Debug, FromRow)]
pub struct TagRow {
    pub id: Uuid,
    pub name: String,
    pub color: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<TagRow> for Tag {
    fn from(row: TagRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            color: row.color,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

pub async fn list<'e>(db: impl PgExecutor<'e>, user_id: Uuid) -> sqlx::Result<Vec<Tag>> {
    let rows = sqlx::query_as::<_, TagRow>(
        "SELECT id, name, color, created_at, updated_at FROM tags WHERE user_id = $1 ORDER BY lower(name)",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn get<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<Tag>> {
    let row = sqlx::query_as::<_, TagRow>(
        "SELECT id, name, color, created_at, updated_at FROM tags WHERE user_id = $1 AND id = $2",
    )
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
    color: Option<&str>,
) -> sqlx::Result<Tag> {
    let row = sqlx::query_as::<_, TagRow>(
        "INSERT INTO tags (id, user_id, name, color) VALUES ($1, $2, $3, $4)
         RETURNING id, name, color, created_at, updated_at",
    )
    .bind(id)
    .bind(user_id)
    .bind(name)
    .bind(color.unwrap_or(DEFAULT_TAG_COLOR))
    .fetch_one(db)
    .await?;
    Ok(row.into())
}

pub async fn update<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    id: Uuid,
    name: Option<&str>,
    color: Option<&str>,
) -> sqlx::Result<Option<Tag>> {
    let row = sqlx::query_as::<_, TagRow>(
        "UPDATE tags SET name = COALESCE($3, name), color = COALESCE($4, color), updated_at = now()
         WHERE user_id = $1 AND id = $2
         RETURNING id, name, color, created_at, updated_at",
    )
    .bind(user_id)
    .bind(id)
    .bind(name)
    .bind(color)
    .fetch_optional(db)
    .await?;
    Ok(row.map(Into::into))
}

pub async fn delete<'e>(db: impl PgExecutor<'e>, user_id: Uuid, id: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query("DELETE FROM tags WHERE user_id = $1 AND id = $2")
        .bind(user_id)
        .bind(id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// Bumps the tasks carrying a tag before it changes or disappears.
pub async fn touch_tagged_tasks<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    tag_id: Uuid,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE tasks SET updated_at = now()
         WHERE user_id = $1 AND id IN (SELECT task_id FROM task_tags WHERE tag_id = $2)",
    )
    .bind(user_id)
    .bind(tag_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Counts how many of `tag_ids` belong to the user.
pub async fn count_owned<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    tag_ids: &[Uuid],
) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM tags WHERE user_id = $1 AND id = ANY($2)")
        .bind(user_id)
        .bind(tag_ids)
        .fetch_one(db)
        .await
}

/// Replaces a task's tags. Run inside a transaction.
pub async fn replace_task_tags(
    conn: &mut sqlx::PgConnection,
    user_id: Uuid,
    task_id: Uuid,
    tag_ids: &[Uuid],
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM task_tags WHERE user_id = $1 AND task_id = $2")
        .bind(user_id)
        .bind(task_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "INSERT INTO task_tags (task_id, tag_id, user_id)
         SELECT $2, tag_id, $1 FROM UNNEST($3::uuid[]) AS tag_id
         ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .bind(task_id)
    .bind(tag_ids)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn attach<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    task_id: Uuid,
    tag_id: Uuid,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO task_tags (task_id, tag_id, user_id) VALUES ($2, $3, $1) ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .bind(task_id)
    .bind(tag_id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn detach<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    task_id: Uuid,
    tag_id: Uuid,
) -> sqlx::Result<bool> {
    let result =
        sqlx::query("DELETE FROM task_tags WHERE user_id = $1 AND task_id = $2 AND tag_id = $3")
            .bind(user_id)
            .bind(task_id)
            .bind(tag_id)
            .execute(db)
            .await?;
    Ok(result.rows_affected() == 1)
}
