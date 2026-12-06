//! JSON export and import of the complete local database.

use chrono::{DateTime, Utc};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use softfern_tasks_shared::validation::is_hex_color;
use softfern_tasks_shared::{Project, Tag, Task, TaskQuery};

use crate::convert::{date, now, time, ts};
use crate::{Database, DbError, DbResult};

/// Identifies Softfern Tasks export files.
pub const EXPORT_FORMAT: &str = "softfern-tasks";
/// The current export file version.
pub const EXPORT_VERSION: u32 = 1;

/// The contents of an export file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportBundle {
    /// Always [`EXPORT_FORMAT`].
    pub format: String,
    /// The file version.
    pub version: u32,
    /// When the export was created.
    pub exported_at: DateTime<Utc>,
    /// Every project.
    pub projects: Vec<Project>,
    /// Every tag.
    pub tags: Vec<Tag>,
    /// Every task with its tags and subtasks.
    pub tasks: Vec<Task>,
}

/// How an import treats existing data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    /// Add imported rows and overwrite rows with the same id.
    Merge,
    /// Delete all local data first.
    Replace,
}

/// Counts of imported rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportSummary {
    /// Imported projects.
    pub projects: usize,
    /// Imported tags.
    pub tags: usize,
    /// Imported tasks.
    pub tasks: usize,
}

impl ExportBundle {
    /// Parses and checks an export file.
    pub fn from_json(json: &str) -> DbResult<Self> {
        let bundle: Self =
            serde_json::from_str(json).map_err(|error| DbError::InvalidData(error.to_string()))?;
        if bundle.format != EXPORT_FORMAT {
            return Err(DbError::InvalidData(
                "this is not a Softfern Tasks export".into(),
            ));
        }
        if bundle.version > EXPORT_VERSION {
            return Err(DbError::InvalidData(format!(
                "export version {} is newer than this application supports",
                bundle.version
            )));
        }
        let bad_color = bundle
            .projects
            .iter()
            .map(|project| &project.color)
            .chain(bundle.tags.iter().map(|tag| &tag.color))
            .find(|color| !is_hex_color(color));
        if let Some(color) = bad_color {
            return Err(DbError::InvalidData(format!("invalid color {color}")));
        }
        Ok(bundle)
    }

    /// Serializes the bundle as pretty-printed JSON.
    pub fn to_json(&self) -> DbResult<String> {
        serde_json::to_string_pretty(self).map_err(|error| DbError::InvalidData(error.to_string()))
    }
}

impl Database {
    /// Captures every project, tag, and task.
    pub fn export(&self) -> DbResult<ExportBundle> {
        Ok(ExportBundle {
            format: EXPORT_FORMAT.into(),
            version: EXPORT_VERSION,
            exported_at: now(),
            projects: self.list_projects()?,
            tags: self.list_tags()?,
            tasks: self.list_tasks(&TaskQuery::default(), Utc::now().date_naive())?,
        })
    }

    /// Imports a bundle in a single transaction; nothing changes on error.
    /// Imported rows are marked as pending changes for synchronization.
    pub fn import(&mut self, bundle: &ExportBundle, mode: ImportMode) -> DbResult<ImportSummary> {
        let transaction = self.conn.transaction()?;
        if mode == ImportMode::Replace {
            transaction.execute_batch(
                "DELETE FROM task_tags; DELETE FROM subtasks; DELETE FROM tasks;
                 DELETE FROM tags; DELETE FROM projects;",
            )?;
        }
        for project in &bundle.projects {
            transaction.execute(
                "INSERT INTO projects (id, name, description, color, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (id) DO UPDATE SET name = excluded.name,
                     description = excluded.description, color = excluded.color,
                     updated_at = excluded.updated_at, dirty = 1",
                params![
                    project.id.to_string(),
                    project.name,
                    project.description,
                    project.color,
                    ts(project.created_at),
                    ts(project.updated_at),
                ],
            )?;
        }
        for tag in &bundle.tags {
            // A tag with the same name but another id is reused.
            transaction
                .execute(
                    "INSERT INTO tags (id, name, color, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT (id) DO UPDATE SET name = excluded.name,
                         color = excluded.color, updated_at = excluded.updated_at, dirty = 1",
                    params![
                        tag.id.to_string(),
                        tag.name,
                        tag.color,
                        ts(tag.created_at),
                        ts(tag.updated_at)
                    ],
                )
                .map_err(|error| crate::map_unique(error, "duplicate tag name in import"))
                .or_else(|error| match error {
                    DbError::Conflict(_) => Ok(0),
                    other => Err(other),
                })?;
        }
        for task in &bundle.tasks {
            transaction.execute(
                "INSERT INTO tasks (id, title, description, due_date, due_time, priority, status,
                                    project_id, completed_at, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7,
                         (SELECT id FROM projects WHERE id = ?8), ?9, ?10, ?11)
                 ON CONFLICT (id) DO UPDATE SET title = excluded.title,
                     description = excluded.description, due_date = excluded.due_date,
                     due_time = excluded.due_time, priority = excluded.priority,
                     status = excluded.status, project_id = excluded.project_id,
                     completed_at = excluded.completed_at, updated_at = excluded.updated_at,
                     dirty = 1",
                params![
                    task.id.to_string(),
                    task.title,
                    task.description,
                    task.due_date.map(date),
                    task.due_time.map(time),
                    task.priority.rank(),
                    task.status.as_str(),
                    task.project_id.map(|id| id.to_string()),
                    task.completed_at.map(ts),
                    ts(task.created_at),
                    ts(task.updated_at),
                ],
            )?;
            transaction.execute(
                "DELETE FROM task_tags WHERE task_id = ?1",
                [task.id.to_string()],
            )?;
            for tag in &task.tags {
                transaction.execute(
                    "INSERT OR IGNORE INTO task_tags (task_id, tag_id)
                     SELECT ?1, id FROM tags WHERE id = ?2 OR name = ?3 COLLATE NOCASE LIMIT 1",
                    params![task.id.to_string(), tag.id.to_string(), tag.name],
                )?;
            }
            for subtask in &task.subtasks {
                transaction.execute(
                    "INSERT INTO subtasks (id, task_id, title, completed, position, created_at,
                                           updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT (id) DO UPDATE SET title = excluded.title,
                         completed = excluded.completed, position = excluded.position,
                         updated_at = excluded.updated_at",
                    params![
                        subtask.id.to_string(),
                        task.id.to_string(),
                        subtask.title,
                        subtask.completed,
                        subtask.position,
                        ts(subtask.created_at),
                        ts(subtask.updated_at),
                    ],
                )?;
            }
        }
        transaction.commit()?;
        Ok(ImportSummary {
            projects: bundle.projects.len(),
            tags: bundle.tags.len(),
            tasks: bundle.tasks.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProjectDraft, TagDraft, TaskDraft};

    fn sample() -> Database {
        let mut database = Database::open_in_memory().unwrap();
        let project = database
            .create_project(&ProjectDraft::named("Travel"))
            .unwrap();
        let tag = database.create_tag(&TagDraft::named("booking")).unwrap();
        let task = database
            .create_task(&TaskDraft {
                project_id: Some(project.id),
                tag_ids: vec![tag.id],
                due_date: chrono::NaiveDate::from_ymd_opt(2026, 7, 1),
                ..TaskDraft::titled("Book flights")
            })
            .unwrap();
        database.add_subtask(task.id, "Compare prices").unwrap();
        database
    }

    #[test]
    fn export_import_round_trip_into_empty_database() {
        let source = sample();
        let json = source.export().unwrap().to_json().unwrap();
        let bundle = ExportBundle::from_json(&json).unwrap();

        let mut target = Database::open_in_memory().unwrap();
        let summary = target.import(&bundle, ImportMode::Merge).unwrap();
        assert_eq!((summary.projects, summary.tags, summary.tasks), (1, 1, 1));
        let original = &source.export().unwrap().tasks[0];
        let imported = target.get_task(original.id).unwrap();
        assert_eq!(&imported, original);
    }

    #[test]
    fn replace_removes_existing_data_and_merge_keeps_it() {
        let bundle = sample().export().unwrap();
        let mut target = Database::open_in_memory().unwrap();
        target.create_task(&TaskDraft::titled("Existing")).unwrap();

        target.import(&bundle, ImportMode::Merge).unwrap();
        assert_eq!(target.export().unwrap().tasks.len(), 2);
        // Importing the same data twice is idempotent.
        target.import(&bundle, ImportMode::Merge).unwrap();
        assert_eq!(target.export().unwrap().tasks.len(), 2);

        target.import(&bundle, ImportMode::Replace).unwrap();
        assert_eq!(target.export().unwrap().tasks.len(), 1);
    }

    #[test]
    fn rejects_foreign_or_future_files() {
        assert!(matches!(
            ExportBundle::from_json("{}"),
            Err(DbError::InvalidData(_))
        ));
        let mut bundle = sample().export().unwrap();
        bundle.version = EXPORT_VERSION + 1;
        assert!(ExportBundle::from_json(&bundle.to_json().unwrap()).is_err());
        bundle.version = EXPORT_VERSION;
        bundle.format = "other".into();
        assert!(ExportBundle::from_json(&bundle.to_json().unwrap()).is_err());
    }
}
