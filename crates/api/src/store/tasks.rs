//! Tasks, including search, filtering, sorting, and pagination.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use softfern_tasks_shared::api::TaskResponse;
use softfern_tasks_shared::query::like_pattern;
use softfern_tasks_shared::{
    DueFilter, Priority, ProjectFilter, StatusFilter, Subtask, Tag, TaskQuery, TaskSort, TaskStatus,
};
use sqlx::{FromRow, PgConnection, PgExecutor, Postgres, QueryBuilder};
use uuid::Uuid;

use super::subtasks::SubtaskRow;
use super::tags::TagRow;

/// A task row without tags and subtasks.
#[derive(Debug, Clone, FromRow)]
pub struct TaskRow {
    pub id: Uuid,
    pub project_id: Option<Uuid>,
    pub title: String,
    pub description: String,
    pub due_date: Option<NaiveDate>,
    pub due_time: Option<NaiveTime>,
    pub priority: i16,
    pub status: String,
    pub completed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl TaskRow {
    /// The decoded priority; the database constraint guarantees validity.
    pub fn priority(&self) -> Priority {
        Priority::from_rank(self.priority.into()).unwrap_or_default()
    }

    /// The decoded status; the database constraint guarantees validity.
    pub fn status(&self) -> TaskStatus {
        self.status.parse().unwrap_or_default()
    }

    fn into_response(self, tags: Vec<Tag>, subtasks: Vec<Subtask>) -> TaskResponse {
        TaskResponse {
            priority: self.priority(),
            status: self.status(),
            id: self.id,
            title: self.title,
            description: self.description,
            due_date: self.due_date,
            due_time: self.due_time,
            project_id: self.project_id,
            tags,
            subtasks,
            completed_at: self.completed_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

/// The full set of writable task columns.
#[derive(Debug, Clone)]
pub struct TaskValues {
    pub title: String,
    pub description: String,
    pub due_date: Option<NaiveDate>,
    pub due_time: Option<NaiveTime>,
    pub priority: Priority,
    pub status: TaskStatus,
    pub project_id: Option<Uuid>,
}

const COLUMNS: &str = "id, project_id, title, description, due_date, due_time, priority, status, \
                       completed_at, created_at, updated_at";

/// Loads tags and subtasks for a batch of task rows.
pub async fn hydrate(
    conn: &mut PgConnection,
    user_id: Uuid,
    rows: Vec<TaskRow>,
) -> sqlx::Result<Vec<TaskResponse>> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();

    #[derive(FromRow)]
    struct LinkedTag {
        task_id: Uuid,
        #[sqlx(flatten)]
        tag: TagRow,
    }
    let links = sqlx::query_as::<_, LinkedTag>(
        "SELECT tt.task_id, g.id, g.name, g.color, g.created_at, g.updated_at
         FROM task_tags tt JOIN tags g ON g.id = tt.tag_id
         WHERE tt.user_id = $1 AND tt.task_id = ANY($2)
         ORDER BY lower(g.name)",
    )
    .bind(user_id)
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    let mut tags: HashMap<Uuid, Vec<Tag>> = HashMap::new();
    for link in links {
        tags.entry(link.task_id).or_default().push(link.tag.into());
    }

    let subtask_rows = sqlx::query_as::<_, SubtaskRow>(
        "SELECT id, task_id, title, completed, position, created_at, updated_at
         FROM subtasks WHERE user_id = $1 AND task_id = ANY($2)
         ORDER BY position, created_at",
    )
    .bind(user_id)
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    let mut subtasks: HashMap<Uuid, Vec<Subtask>> = HashMap::new();
    for row in subtask_rows {
        subtasks.entry(row.task_id).or_default().push(row.into());
    }

    Ok(rows
        .into_iter()
        .map(|row| {
            let id = row.id;
            row.into_response(
                tags.remove(&id).unwrap_or_default(),
                subtasks.remove(&id).unwrap_or_default(),
            )
        })
        .collect())
}

fn push_filters(
    builder: &mut QueryBuilder<Postgres>,
    user_id: Uuid,
    query: &TaskQuery,
    today: NaiveDate,
) {
    builder.push(" WHERE t.user_id = ").push_bind(user_id);
    if let Some(search) = query.search_text() {
        let pattern = like_pattern(search);
        builder
            .push(" AND (t.title ILIKE ")
            .push_bind(pattern.clone())
            .push(" ESCAPE '\\' OR t.description ILIKE ")
            .push_bind(pattern)
            .push(" ESCAPE '\\')");
    }
    match query.status {
        StatusFilter::Any => {}
        StatusFilter::Open => {
            builder.push(" AND t.status IN ('todo', 'in_progress')");
        }
        StatusFilter::Only(status) => {
            builder.push(" AND t.status = ").push_bind(status.as_str());
        }
    }
    if let Some(priority) = query.priority {
        builder
            .push(" AND t.priority = ")
            .push_bind(priority.rank());
    }
    match query.project {
        ProjectFilter::Any => {}
        ProjectFilter::NoProject => {
            builder.push(" AND t.project_id IS NULL");
        }
        ProjectFilter::Project(id) => {
            builder.push(" AND t.project_id = ").push_bind(id);
        }
    }
    if !query.tag_ids.is_empty() {
        // Tasks must carry every requested tag.
        let count = i64::try_from(query.tag_ids.len()).unwrap_or(i64::MAX);
        builder
            .push(" AND (SELECT COUNT(DISTINCT x.tag_id) FROM task_tags x WHERE x.task_id = t.id AND x.tag_id = ANY(")
            .push_bind(query.tag_ids.clone())
            .push(")) = ")
            .push_bind(count);
    }
    match query.due {
        DueFilter::Any => {}
        DueFilter::Overdue => {
            builder
                .push(" AND t.status IN ('todo', 'in_progress') AND t.due_date < ")
                .push_bind(today);
        }
        DueFilter::Today => {
            builder.push(" AND t.due_date = ").push_bind(today);
        }
        DueFilter::Upcoming { days } => {
            builder
                .push(" AND t.due_date > ")
                .push_bind(today)
                .push(" AND t.due_date <= ")
                .push_bind(today + chrono::Days::new(u64::from(days)));
        }
        DueFilter::NoDate => {
            builder.push(" AND t.due_date IS NULL");
        }
        DueFilter::Range { from, to } => {
            builder.push(" AND t.due_date IS NOT NULL");
            if let Some(from) = from {
                builder.push(" AND t.due_date >= ").push_bind(from);
            }
            if let Some(to) = to {
                builder.push(" AND t.due_date <= ").push_bind(to);
            }
        }
    }
}

fn order_by(query: &TaskQuery) -> String {
    let direction = query.order.sql();
    let primary = match query.sort {
        TaskSort::CreatedAt => format!("t.created_at {direction}"),
        TaskSort::UpdatedAt => format!("t.updated_at {direction}"),
        TaskSort::DueDate => format!(
            "t.due_date {direction} NULLS LAST, t.due_time {direction} NULLS LAST, t.priority DESC"
        ),
        TaskSort::Priority => format!("t.priority {direction}, t.due_date ASC NULLS LAST"),
        TaskSort::Title => format!("lower(t.title) {direction}"),
    };
    format!(" ORDER BY {primary}, t.created_at DESC, t.id")
}

/// One page of matching tasks plus the total number of matches.
pub async fn list(
    conn: &mut PgConnection,
    user_id: Uuid,
    query: &TaskQuery,
    today: NaiveDate,
    limit: i64,
    offset: i64,
) -> sqlx::Result<(Vec<TaskResponse>, i64)> {
    let mut count = QueryBuilder::<Postgres>::new("SELECT COUNT(*) FROM tasks t");
    push_filters(&mut count, user_id, query, today);
    let total: i64 = count.build_query_scalar().fetch_one(&mut *conn).await?;

    let mut select = QueryBuilder::<Postgres>::new(
        "SELECT t.id, t.project_id, t.title, t.description, t.due_date, t.due_time, t.priority, \
         t.status, t.completed_at, t.created_at, t.updated_at FROM tasks t",
    );
    push_filters(&mut select, user_id, query, today);
    select.push(order_by(query));
    select
        .push(" LIMIT ")
        .push_bind(limit)
        .push(" OFFSET ")
        .push_bind(offset);
    let rows: Vec<TaskRow> = select.build_query_as().fetch_all(&mut *conn).await?;
    Ok((hydrate(conn, user_id, rows).await?, total))
}

pub async fn find_row<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    id: Uuid,
    lock: bool,
) -> sqlx::Result<Option<TaskRow>> {
    let sql = format!(
        "SELECT {COLUMNS} FROM tasks WHERE user_id = $1 AND id = $2{}",
        if lock { " FOR UPDATE" } else { "" }
    );
    sqlx::query_as::<_, TaskRow>(sqlx::AssertSqlSafe(sql))
        .bind(user_id)
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn get(
    conn: &mut PgConnection,
    user_id: Uuid,
    id: Uuid,
) -> sqlx::Result<Option<TaskResponse>> {
    let Some(row) = find_row(&mut *conn, user_id, id, false).await? else {
        return Ok(None);
    };
    Ok(hydrate(conn, user_id, vec![row]).await?.pop())
}

pub async fn insert<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    id: Uuid,
    values: &TaskValues,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO tasks (id, user_id, project_id, title, description, due_date, due_time,
                            priority, status, completed_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, CASE WHEN $9 = 'completed' THEN now() END)",
    )
    .bind(id)
    .bind(user_id)
    .bind(values.project_id)
    .bind(values.title.trim())
    .bind(&values.description)
    .bind(values.due_date)
    .bind(values.due_time)
    .bind(values.priority.rank())
    .bind(values.status.as_str())
    .execute(db)
    .await?;
    Ok(())
}

/// Writes every column, maintaining `completed_at` and `updated_at`.
pub async fn write<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    id: Uuid,
    values: &TaskValues,
) -> sqlx::Result<bool> {
    let result = sqlx::query(
        "UPDATE tasks SET project_id = $3, title = $4, description = $5, due_date = $6,
                due_time = $7, priority = $8, status = $9,
                completed_at = CASE WHEN $9 = 'completed' THEN COALESCE(completed_at, now()) END,
                updated_at = now()
         WHERE user_id = $1 AND id = $2",
    )
    .bind(user_id)
    .bind(id)
    .bind(values.project_id)
    .bind(values.title.trim())
    .bind(&values.description)
    .bind(values.due_date)
    .bind(values.due_time)
    .bind(values.priority.rank())
    .bind(values.status.as_str())
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn set_status<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    id: Uuid,
    status: TaskStatus,
) -> sqlx::Result<bool> {
    let result = sqlx::query(
        "UPDATE tasks SET status = $3,
                completed_at = CASE WHEN $3 = 'completed' THEN COALESCE(completed_at, now()) END,
                updated_at = now()
         WHERE user_id = $1 AND id = $2",
    )
    .bind(user_id)
    .bind(id)
    .bind(status.as_str())
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn touch<'e>(db: impl PgExecutor<'e>, user_id: Uuid, id: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query("UPDATE tasks SET updated_at = now() WHERE user_id = $1 AND id = $2")
        .bind(user_id)
        .bind(id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn delete<'e>(db: impl PgExecutor<'e>, user_id: Uuid, id: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query("DELETE FROM tasks WHERE user_id = $1 AND id = $2")
        .bind(user_id)
        .bind(id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn project_exists<'e>(
    db: impl PgExecutor<'e>,
    user_id: Uuid,
    id: Uuid,
) -> sqlx::Result<bool> {
    let found: Option<bool> =
        sqlx::query_scalar("SELECT TRUE FROM projects WHERE user_id = $1 AND id = $2")
            .bind(user_id)
            .bind(id)
            .fetch_optional(db)
            .await?;
    Ok(found.is_some())
}
