//! Task storage, search, and statistics.

use std::collections::HashMap;

use chrono::{NaiveDate, NaiveTime};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use softfern_tasks_shared::query::like_pattern;
use softfern_tasks_shared::validation::{
    MAX_TAGS_PER_TASK, MAX_TITLE_LEN, check_description, check_due, check_title,
};
use softfern_tasks_shared::{
    DueFilter, Priority, ProjectFilter, StatusFilter, Subtask, Tag, Task, TaskQuery, TaskSort,
    TaskStats, TaskStatus, ValidationErrors,
};
use uuid::Uuid;

use crate::convert::{
    date, now, opt_text, parse_date, parse_priority, parse_status, parse_time, parse_ts,
    parse_uuid, text, time, ts,
};
use crate::subtasks::subtask_from_row;
use crate::tags::tag_from_row;
use crate::{Database, DbError, DbResult};

/// The editable fields of a task.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TaskDraft {
    /// Short summary.
    pub title: String,
    /// Longer notes.
    pub description: String,
    /// Due day.
    pub due_date: Option<NaiveDate>,
    /// Due time; requires `due_date`.
    pub due_time: Option<NaiveTime>,
    /// Importance.
    pub priority: Priority,
    /// Lifecycle state.
    pub status: TaskStatus,
    /// Owning project.
    pub project_id: Option<Uuid>,
    /// Attached tags; replaces the existing set on update.
    pub tag_ids: Vec<Uuid>,
}

impl TaskDraft {
    /// A draft with only a title.
    #[must_use]
    pub fn titled(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }

    /// A draft holding a task's current values.
    #[must_use]
    pub fn from_task(task: &Task) -> Self {
        Self {
            title: task.title.clone(),
            description: task.description.clone(),
            due_date: task.due_date,
            due_time: task.due_time,
            priority: task.priority,
            status: task.status,
            project_id: task.project_id,
            tag_ids: task.tags.iter().map(|tag| tag.id).collect(),
        }
    }

    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::default();
        check_title(&mut errors, "title", &self.title, MAX_TITLE_LEN);
        check_description(&mut errors, "description", &self.description);
        check_due(&mut errors, self.due_date, self.due_time);
        if self.tag_ids.len() > MAX_TAGS_PER_TASK {
            errors.add(
                "tag_ids",
                format!("must contain at most {MAX_TAGS_PER_TASK} tags"),
            );
        }
        errors.finish()
    }
}

const TASK_COLUMNS: &str = "t.id, t.title, t.description, t.due_date, t.due_time, t.priority, \
     t.status, t.project_id, t.completed_at, t.created_at, t.updated_at";

fn task_from_row(row: &rusqlite::Row<'_>) -> DbResult<Task> {
    Ok(Task {
        id: parse_uuid("tasks.id", &text(row, "id")?)?,
        title: text(row, "title")?,
        description: text(row, "description")?,
        due_date: opt_text(row, "due_date")?
            .map(|value| parse_date("tasks.due_date", &value))
            .transpose()?,
        due_time: opt_text(row, "due_time")?
            .map(|value| parse_time("tasks.due_time", &value))
            .transpose()?,
        priority: parse_priority(row.get("priority")?)?,
        status: parse_status(&text(row, "status")?)?,
        project_id: opt_text(row, "project_id")?
            .map(|value| parse_uuid("tasks.project_id", &value))
            .transpose()?,
        tags: Vec::new(),
        subtasks: Vec::new(),
        completed_at: opt_text(row, "completed_at")?
            .map(|value| parse_ts("tasks.completed_at", &value))
            .transpose()?,
        created_at: parse_ts("tasks.created_at", &text(row, "created_at")?)?,
        updated_at: parse_ts("tasks.updated_at", &text(row, "updated_at")?)?,
    })
}

/// Loads the tags and subtasks of `tasks` in a few batched queries.
pub(crate) fn hydrate(conn: &Connection, tasks: &mut [Task]) -> DbResult<()> {
    if tasks.is_empty() {
        return Ok(());
    }
    let mut tags: HashMap<Uuid, Vec<Tag>> = HashMap::new();
    let mut subtasks: HashMap<Uuid, Vec<Subtask>> = HashMap::new();
    for chunk in tasks.chunks(500) {
        let ids: Vec<Value> = chunk
            .iter()
            .map(|task| Value::Text(task.id.to_string()))
            .collect();
        let placeholders = vec!["?"; ids.len()].join(",");

        let mut statement = conn.prepare(&format!(
            "SELECT tt.task_id, g.id, g.name, g.color, g.created_at, g.updated_at
             FROM task_tags tt JOIN tags g ON g.id = tt.tag_id
             WHERE tt.task_id IN ({placeholders}) ORDER BY g.name COLLATE NOCASE"
        ))?;
        let mut rows = statement.query(params_from_iter(ids.iter()))?;
        while let Some(row) = rows.next()? {
            let task_id = parse_uuid("task_tags.task_id", &text(row, "task_id")?)?;
            tags.entry(task_id).or_default().push(tag_from_row(row)?);
        }

        let mut statement = conn.prepare(&format!(
            "SELECT id, task_id, title, completed, position, created_at, updated_at
             FROM subtasks WHERE task_id IN ({placeholders}) ORDER BY position, created_at"
        ))?;
        let mut rows = statement.query(params_from_iter(ids.iter()))?;
        while let Some(row) = rows.next()? {
            let subtask = subtask_from_row(row)?;
            subtasks.entry(subtask.task_id).or_default().push(subtask);
        }
    }
    for task in tasks {
        task.tags = tags.remove(&task.id).unwrap_or_default();
        task.subtasks = subtasks.remove(&task.id).unwrap_or_default();
    }
    Ok(())
}

pub(crate) fn replace_tags(conn: &Connection, task_id: Uuid, tag_ids: &[Uuid]) -> DbResult<()> {
    conn.execute(
        "DELETE FROM task_tags WHERE task_id = ?1",
        [task_id.to_string()],
    )?;
    let mut statement =
        conn.prepare("INSERT OR IGNORE INTO task_tags (task_id, tag_id) VALUES (?1, ?2)")?;
    for tag_id in tag_ids {
        statement
            .execute(params![task_id.to_string(), tag_id.to_string()])
            .map_err(|error| {
                if let rusqlite::Error::SqliteFailure(failure, _) = &error {
                    if failure.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY {
                        return DbError::NotFound("tag");
                    }
                }
                DbError::Sqlite(error)
            })?;
    }
    Ok(())
}

fn ensure_project(conn: &Connection, project_id: Option<Uuid>) -> DbResult<()> {
    if let Some(id) = project_id {
        let exists = conn
            .query_row(
                "SELECT 1 FROM projects WHERE id = ?1",
                [id.to_string()],
                |_| Ok(()),
            )
            .optional()?;
        if exists.is_none() {
            return Err(DbError::NotFound("project"));
        }
    }
    Ok(())
}

fn completed_at_for(status: TaskStatus, previous: Option<&str>, stamp: &str) -> Option<String> {
    match (status, previous) {
        (TaskStatus::Completed, Some(previous)) => Some(previous.to_owned()),
        (TaskStatus::Completed, None) => Some(stamp.to_owned()),
        _ => None,
    }
}

impl Database {
    /// Fetches one task with its tags and subtasks.
    pub fn get_task(&self, id: Uuid) -> DbResult<Task> {
        let sql = format!("SELECT {TASK_COLUMNS} FROM tasks t WHERE t.id = ?1");
        let mut statement = self.conn.prepare(&sql)?;
        let mut rows = statement.query([id.to_string()])?;
        let mut task = match rows.next()? {
            Some(row) => task_from_row(row)?,
            None => return Err(DbError::NotFound("task")),
        };
        hydrate(&self.conn, std::slice::from_mut(&mut task))?;
        Ok(task)
    }

    /// Creates a task.
    pub fn create_task(&mut self, draft: &TaskDraft) -> DbResult<Task> {
        draft.validate()?;
        let id = Uuid::new_v4();
        let stamp = ts(now());
        let transaction = self.conn.transaction()?;
        ensure_project(&transaction, draft.project_id)?;
        transaction.execute(
            "INSERT INTO tasks (id, title, description, due_date, due_time, priority, status,
                                project_id, completed_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
            params![
                id.to_string(),
                draft.title.trim(),
                draft.description,
                draft.due_date.map(date),
                draft.due_time.map(time),
                draft.priority.rank(),
                draft.status.as_str(),
                draft.project_id.map(|id| id.to_string()),
                completed_at_for(draft.status, None, &stamp),
                stamp,
            ],
        )?;
        replace_tags(&transaction, id, &draft.tag_ids)?;
        transaction.commit()?;
        self.get_task(id)
    }

    /// Replaces a task's editable fields and tag set.
    pub fn update_task(&mut self, id: Uuid, draft: &TaskDraft) -> DbResult<Task> {
        draft.validate()?;
        let stamp = ts(now());
        let transaction = self.conn.transaction()?;
        let previous: Option<Option<String>> = transaction
            .query_row(
                "SELECT completed_at FROM tasks WHERE id = ?1",
                [id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(previous) = previous else {
            return Err(DbError::NotFound("task"));
        };
        ensure_project(&transaction, draft.project_id)?;
        transaction.execute(
            "UPDATE tasks SET title = ?2, description = ?3, due_date = ?4, due_time = ?5,
                    priority = ?6, status = ?7, project_id = ?8, completed_at = ?9,
                    updated_at = ?10, dirty = 1
             WHERE id = ?1",
            params![
                id.to_string(),
                draft.title.trim(),
                draft.description,
                draft.due_date.map(date),
                draft.due_time.map(time),
                draft.priority.rank(),
                draft.status.as_str(),
                draft.project_id.map(|id| id.to_string()),
                completed_at_for(draft.status, previous.as_deref(), &stamp),
                stamp,
            ],
        )?;
        replace_tags(&transaction, id, &draft.tag_ids)?;
        transaction.commit()?;
        self.get_task(id)
    }

    /// Changes only the status, maintaining `completed_at`.
    pub fn set_task_status(&self, id: Uuid, status: TaskStatus) -> DbResult<Task> {
        let stamp = ts(now());
        let completed_at = (status == TaskStatus::Completed).then(|| stamp.clone());
        let changed = self.conn.execute(
            "UPDATE tasks SET status = ?2,
                    completed_at = CASE WHEN ?2 = 'completed' THEN COALESCE(completed_at, ?3)
                                        ELSE NULL END,
                    updated_at = ?4, dirty = 1
             WHERE id = ?1",
            params![id.to_string(), status.as_str(), completed_at, stamp],
        )?;
        if changed == 0 {
            return Err(DbError::NotFound("task"));
        }
        self.get_task(id)
    }

    /// Marks a task completed.
    pub fn complete_task(&self, id: Uuid) -> DbResult<Task> {
        self.set_task_status(id, TaskStatus::Completed)
    }

    /// Reopens a completed or cancelled task.
    pub fn uncomplete_task(&self, id: Uuid) -> DbResult<Task> {
        self.set_task_status(id, TaskStatus::Todo)
    }

    /// Deletes a task with its subtasks and tag links.
    pub fn delete_task(&mut self, id: Uuid) -> DbResult<()> {
        let transaction = self.conn.transaction()?;
        let synced: Option<bool> = transaction
            .query_row(
                "SELECT synced FROM tasks WHERE id = ?1",
                [id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(synced) = synced else {
            return Err(DbError::NotFound("task"));
        };
        transaction.execute("DELETE FROM tasks WHERE id = ?1", [id.to_string()])?;
        if synced {
            crate::sync::record_tombstone(&transaction, "task", id, &ts(now()))?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Searches, filters, and sorts tasks. `today` is the user's local date.
    pub fn list_tasks(&self, query: &TaskQuery, today: NaiveDate) -> DbResult<Vec<Task>> {
        let mut clauses: Vec<String> = Vec::new();
        let mut values: Vec<Value> = Vec::new();
        let mut bind = |value: Value| {
            values.push(value);
            format!("?{}", values.len())
        };

        if let Some(search) = query.search_text() {
            let pattern = bind(Value::Text(like_pattern(search)));
            clauses.push(format!(
                "(t.title LIKE {pattern} ESCAPE '\\' OR t.description LIKE {pattern} ESCAPE '\\')"
            ));
        }
        match query.status {
            StatusFilter::Any => {}
            StatusFilter::Open => clauses.push("t.status IN ('todo', 'in_progress')".into()),
            StatusFilter::Only(status) => {
                let placeholder = bind(Value::Text(status.as_str().into()));
                clauses.push(format!("t.status = {placeholder}"));
            }
        }
        if let Some(priority) = query.priority {
            let placeholder = bind(Value::Integer(priority.rank().into()));
            clauses.push(format!("t.priority = {placeholder}"));
        }
        match query.project {
            ProjectFilter::Any => {}
            ProjectFilter::NoProject => clauses.push("t.project_id IS NULL".into()),
            ProjectFilter::Project(id) => {
                let placeholder = bind(Value::Text(id.to_string()));
                clauses.push(format!("t.project_id = {placeholder}"));
            }
        }
        for tag_id in &query.tag_ids {
            let placeholder = bind(Value::Text(tag_id.to_string()));
            clauses.push(format!(
                "EXISTS (SELECT 1 FROM task_tags x WHERE x.task_id = t.id AND x.tag_id = {placeholder})"
            ));
        }
        let today_text = date(today);
        match query.due {
            DueFilter::Any => {}
            DueFilter::Overdue => {
                let placeholder = bind(Value::Text(today_text));
                clauses.push(format!(
                    "t.status IN ('todo', 'in_progress') AND t.due_date < {placeholder}"
                ));
            }
            DueFilter::Today => {
                let placeholder = bind(Value::Text(today_text));
                clauses.push(format!("t.due_date = {placeholder}"));
            }
            DueFilter::Upcoming { days } => {
                let end = today + chrono::Days::new(u64::from(days));
                let start = bind(Value::Text(today_text));
                let end = bind(Value::Text(date(end)));
                clauses.push(format!("t.due_date > {start} AND t.due_date <= {end}"));
            }
            DueFilter::NoDate => clauses.push("t.due_date IS NULL".into()),
            DueFilter::Range { from, to } => {
                clauses.push("t.due_date IS NOT NULL".into());
                if let Some(from) = from {
                    let placeholder = bind(Value::Text(date(from)));
                    clauses.push(format!("t.due_date >= {placeholder}"));
                }
                if let Some(to) = to {
                    let placeholder = bind(Value::Text(date(to)));
                    clauses.push(format!("t.due_date <= {placeholder}"));
                }
            }
        }

        let direction = query.order.sql();
        let order_by = match query.sort {
            TaskSort::CreatedAt => format!("t.created_at {direction}"),
            TaskSort::UpdatedAt => format!("t.updated_at {direction}"),
            TaskSort::DueDate => format!(
                "t.due_date IS NULL, t.due_date {direction}, t.due_time IS NULL, \
                 t.due_time {direction}, t.priority DESC"
            ),
            TaskSort::Priority => format!(
                "t.priority {direction}, t.due_date IS NULL, t.due_date ASC, t.due_time ASC"
            ),
            TaskSort::Title => format!("t.title COLLATE NOCASE {direction}"),
        };
        let where_clause = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let sql = format!(
            "SELECT {TASK_COLUMNS} FROM tasks t {where_clause} ORDER BY {order_by}, t.created_at DESC"
        );

        let mut statement = self.conn.prepare(&sql)?;
        let mut rows = statement.query(params_from_iter(values.iter()))?;
        let mut tasks = Vec::new();
        while let Some(row) = rows.next()? {
            tasks.push(task_from_row(row)?);
        }
        hydrate(&self.conn, &mut tasks)?;
        Ok(tasks)
    }

    /// The most recently modified tasks.
    pub fn recently_updated(&self, limit: usize) -> DbResult<Vec<Task>> {
        let sql = format!("SELECT {TASK_COLUMNS} FROM tasks t ORDER BY t.updated_at DESC LIMIT ?1");
        let mut statement = self.conn.prepare(&sql)?;
        let mut rows = statement.query([i64::try_from(limit).unwrap_or(i64::MAX)])?;
        let mut tasks = Vec::new();
        while let Some(row) = rows.next()? {
            tasks.push(task_from_row(row)?);
        }
        hydrate(&self.conn, &mut tasks)?;
        Ok(tasks)
    }

    /// Dashboard statistics. `today` is the user's local date and
    /// `day_start` the UTC instant at which that local day began.
    pub fn task_stats(
        &self,
        today: NaiveDate,
        day_start: chrono::DateTime<chrono::Utc>,
    ) -> DbResult<TaskStats> {
        let count = |value: i64| u32::try_from(value).unwrap_or(0);
        self.conn
            .query_row(
                "SELECT COUNT(*),
                        COALESCE(SUM(status IN ('todo', 'in_progress')), 0),
                        COALESCE(SUM(status = 'in_progress'), 0),
                        COALESCE(SUM(status = 'completed'), 0),
                        COALESCE(SUM(status = 'cancelled'), 0),
                        COALESCE(SUM(status IN ('todo', 'in_progress') AND due_date < ?1), 0),
                        COALESCE(SUM(status IN ('todo', 'in_progress') AND due_date = ?1), 0),
                        COALESCE(SUM(status = 'completed' AND completed_at >= ?2), 0)
                 FROM tasks",
                params![date(today), ts(day_start)],
                |row| {
                    Ok(TaskStats {
                        total: count(row.get(0)?),
                        open: count(row.get(1)?),
                        in_progress: count(row.get(2)?),
                        completed: count(row.get(3)?),
                        cancelled: count(row.get(4)?),
                        overdue: count(row.get(5)?),
                        due_today: count(row.get(6)?),
                        completed_today: count(row.get(7)?),
                    })
                },
            )
            .map_err(DbError::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProjectDraft, TagDraft};
    use softfern_tasks_shared::SortOrder;

    fn day(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).unwrap()
    }

    #[test]
    fn create_update_and_complete_round_trip() {
        let mut database = Database::open_in_memory().unwrap();
        let tag = database.create_tag(&TagDraft::named("Work")).unwrap();
        let mut draft = TaskDraft::titled("  Prepare slides ");
        draft.description = "For Monday".into();
        draft.due_date = Some(day(6, 1));
        draft.due_time = NaiveTime::from_hms_opt(9, 30, 0);
        draft.priority = Priority::High;
        draft.tag_ids = vec![tag.id];
        let task = database.create_task(&draft).unwrap();
        assert_eq!(task.title, "Prepare slides");
        assert_eq!(task.due_time, NaiveTime::from_hms_opt(9, 30, 0));
        assert_eq!(task.tags.len(), 1);
        assert_eq!(task.completed_at, None);

        let mut edit = TaskDraft::from_task(&task);
        edit.status = TaskStatus::InProgress;
        edit.tag_ids.clear();
        let edited = database.update_task(task.id, &edit).unwrap();
        assert_eq!(edited.status, TaskStatus::InProgress);
        assert!(edited.tags.is_empty());
        assert!(edited.updated_at >= task.updated_at);
        assert_eq!(edited.created_at, task.created_at);

        let completed = database.complete_task(task.id).unwrap();
        assert_eq!(completed.status, TaskStatus::Completed);
        let completed_at = completed.completed_at.expect("completion time is recorded");
        // Saving the completed task again keeps the original completion time.
        let resaved = database
            .update_task(task.id, &TaskDraft::from_task(&completed))
            .unwrap();
        assert_eq!(resaved.completed_at, Some(completed_at));

        let reopened = database.uncomplete_task(task.id).unwrap();
        assert_eq!(reopened.status, TaskStatus::Todo);
        assert_eq!(reopened.completed_at, None);

        database.delete_task(task.id).unwrap();
        assert!(matches!(
            database.get_task(task.id),
            Err(DbError::NotFound("task"))
        ));
    }

    #[test]
    fn rejects_invalid_drafts_and_missing_references() {
        let mut database = Database::open_in_memory().unwrap();
        let mut draft = TaskDraft::titled("");
        draft.due_time = NaiveTime::from_hms_opt(8, 0, 0);
        assert!(matches!(
            database.create_task(&draft),
            Err(DbError::Validation(_))
        ));

        let mut draft = TaskDraft::titled("Orphan");
        draft.project_id = Some(Uuid::new_v4());
        assert!(matches!(
            database.create_task(&draft),
            Err(DbError::NotFound("project"))
        ));

        let mut draft = TaskDraft::titled("Unknown tag");
        draft.tag_ids = vec![Uuid::new_v4()];
        assert!(matches!(
            database.create_task(&draft),
            Err(DbError::NotFound("tag"))
        ));
        assert!(
            database
                .list_tasks(&TaskQuery::default(), day(1, 1))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn filters_search_and_sorting() {
        let mut database = Database::open_in_memory().unwrap();
        let today = day(3, 10);
        let project = database
            .create_project(&ProjectDraft::named("Home"))
            .unwrap();
        let urgent = database.create_tag(&TagDraft::named("urgent")).unwrap();
        let errand = database.create_tag(&TagDraft::named("errand")).unwrap();

        let make = |title: &str, due: Option<NaiveDate>, priority: Priority| TaskDraft {
            title: title.into(),
            due_date: due,
            priority,
            ..TaskDraft::default()
        };
        let overdue = database
            .create_task(&make("Pay rent", Some(day(3, 8)), Priority::Urgent))
            .unwrap();
        let mut groceries = make("Buy groceries", Some(today), Priority::Normal);
        groceries.description = "milk, 100% juice".into();
        groceries.project_id = Some(project.id);
        groceries.tag_ids = vec![urgent.id, errand.id];
        let groceries = database.create_task(&groceries).unwrap();
        let mut dentist = make("Dentist", Some(day(3, 14)), Priority::Low);
        dentist.tag_ids = vec![errand.id];
        let dentist = database.create_task(&dentist).unwrap();
        let someday = database
            .create_task(&make("Learn piano", None, Priority::High))
            .unwrap();
        let done = database
            .create_task(&make("Old chore", Some(day(3, 1)), Priority::Normal))
            .unwrap();
        database.complete_task(done.id).unwrap();

        let ids = |query: TaskQuery| -> Vec<Uuid> {
            database
                .list_tasks(&query, today)
                .unwrap()
                .into_iter()
                .map(|task| task.id)
                .collect()
        };

        assert_eq!(
            ids(TaskQuery {
                due: DueFilter::Overdue,
                ..Default::default()
            }),
            [overdue.id]
        );
        assert_eq!(
            ids(TaskQuery {
                due: DueFilter::Today,
                ..Default::default()
            }),
            [groceries.id]
        );
        assert_eq!(
            ids(TaskQuery {
                due: DueFilter::Upcoming { days: 7 },
                ..Default::default()
            }),
            [dentist.id]
        );
        assert_eq!(
            ids(TaskQuery {
                due: DueFilter::NoDate,
                ..Default::default()
            }),
            [someday.id]
        );
        // Search covers descriptions and treats % literally.
        assert_eq!(
            ids(TaskQuery {
                search: Some("100%".into()),
                ..Default::default()
            }),
            [groceries.id]
        );
        assert_eq!(
            ids(TaskQuery {
                search: Some("RENT".into()),
                ..Default::default()
            }),
            [overdue.id]
        );
        // Tag filters require every selected tag.
        assert_eq!(
            ids(TaskQuery {
                tag_ids: vec![errand.id, urgent.id],
                ..Default::default()
            }),
            [groceries.id]
        );
        assert_eq!(
            ids(TaskQuery {
                tag_ids: vec![errand.id],
                ..Default::default()
            })
            .len(),
            2
        );
        assert_eq!(
            ids(TaskQuery {
                project: ProjectFilter::Project(project.id),
                ..Default::default()
            }),
            [groceries.id]
        );
        assert_eq!(
            ids(TaskQuery {
                project: ProjectFilter::NoProject,
                ..Default::default()
            })
            .len(),
            4
        );
        assert_eq!(
            ids(TaskQuery {
                status: StatusFilter::Only(TaskStatus::Completed),
                ..Default::default()
            }),
            [done.id]
        );
        assert_eq!(
            ids(TaskQuery {
                priority: Some(Priority::High),
                ..Default::default()
            }),
            [someday.id]
        );

        let by_priority = ids(TaskQuery {
            status: StatusFilter::Open,
            sort: TaskSort::Priority,
            order: SortOrder::Desc,
            ..Default::default()
        });
        assert_eq!(
            by_priority,
            [overdue.id, someday.id, groceries.id, dentist.id]
        );

        let by_due = ids(TaskQuery {
            status: StatusFilter::Open,
            sort: TaskSort::DueDate,
            order: SortOrder::Asc,
            ..Default::default()
        });
        assert_eq!(by_due, [overdue.id, groceries.id, dentist.id, someday.id]);

        let by_title = ids(TaskQuery {
            sort: TaskSort::Title,
            order: SortOrder::Asc,
            ..Default::default()
        });
        assert_eq!(by_title.first(), Some(&groceries.id));
    }

    #[test]
    fn stats_and_recent_tasks() {
        let mut database = Database::open_in_memory().unwrap();
        let today = day(4, 2);
        let start = chrono::Utc::now() - chrono::Duration::hours(1);
        let late = database
            .create_task(&TaskDraft {
                due_date: Some(day(4, 1)),
                ..TaskDraft::titled("Late")
            })
            .unwrap();
        database
            .create_task(&TaskDraft {
                due_date: Some(today),
                ..TaskDraft::titled("Due")
            })
            .unwrap();
        let done = database.create_task(&TaskDraft::titled("Done")).unwrap();
        database.complete_task(done.id).unwrap();
        database
            .create_task(&TaskDraft {
                status: TaskStatus::Cancelled,
                ..TaskDraft::titled("Nope")
            })
            .unwrap();

        let stats = database.task_stats(today, start).unwrap();
        assert_eq!(
            (stats.total, stats.open, stats.completed, stats.cancelled),
            (4, 2, 1, 1)
        );
        assert_eq!(
            (stats.overdue, stats.due_today, stats.completed_today),
            (1, 1, 1)
        );

        database
            .set_task_status(late.id, TaskStatus::InProgress)
            .unwrap();
        let recent = database.recently_updated(2).unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].id, late.id);
    }
}
