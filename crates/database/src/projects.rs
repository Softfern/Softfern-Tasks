//! Project storage.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, params};
use softfern_tasks_shared::validation::{
    DEFAULT_PROJECT_COLOR, MAX_TITLE_LEN, check_color, check_description, check_title,
};
use softfern_tasks_shared::{Project, ProjectProgress, ValidationErrors};
use uuid::Uuid;

use crate::convert::{now, parse_ts, parse_uuid, text, ts};
use crate::{Database, DbError, DbResult};

/// The editable fields of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectDraft {
    /// Display name.
    pub name: String,
    /// Longer description.
    pub description: String,
    /// Hex color.
    pub color: String,
}

impl ProjectDraft {
    /// A draft with the given name and default color.
    #[must_use]
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: String::new(),
            color: DEFAULT_PROJECT_COLOR.into(),
        }
    }

    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::default();
        check_title(&mut errors, "name", &self.name, MAX_TITLE_LEN);
        check_description(&mut errors, "description", &self.description);
        check_color(&mut errors, "color", &self.color);
        errors.finish()
    }
}

pub(crate) fn project_from_row(row: &rusqlite::Row<'_>) -> DbResult<Project> {
    Ok(Project {
        id: parse_uuid("projects.id", &text(row, "id")?)?,
        name: text(row, "name")?,
        description: text(row, "description")?,
        color: text(row, "color")?,
        created_at: parse_ts("projects.created_at", &text(row, "created_at")?)?,
        updated_at: parse_ts("projects.updated_at", &text(row, "updated_at")?)?,
    })
}

impl Database {
    /// All projects, alphabetically.
    pub fn list_projects(&self) -> DbResult<Vec<Project>> {
        let mut statement = self.conn.prepare(
            "SELECT id, name, description, color, created_at, updated_at
             FROM projects ORDER BY name COLLATE NOCASE, created_at",
        )?;
        let mut rows = statement.query([])?;
        let mut projects = Vec::new();
        while let Some(row) = rows.next()? {
            projects.push(project_from_row(row)?);
        }
        Ok(projects)
    }

    /// Fetches one project.
    pub fn get_project(&self, id: Uuid) -> DbResult<Project> {
        let mut statement = self.conn.prepare(
            "SELECT id, name, description, color, created_at, updated_at FROM projects WHERE id = ?1",
        )?;
        let mut rows = statement.query([id.to_string()])?;
        match rows.next()? {
            Some(row) => project_from_row(row),
            None => Err(DbError::NotFound("project")),
        }
    }

    /// Creates a project.
    pub fn create_project(&self, draft: &ProjectDraft) -> DbResult<Project> {
        draft.validate()?;
        let id = Uuid::new_v4();
        let stamp = ts(now());
        self.conn.execute(
            "INSERT INTO projects (id, name, description, color, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            params![
                id.to_string(),
                draft.name.trim(),
                draft.description,
                draft.color,
                stamp
            ],
        )?;
        self.get_project(id)
    }

    /// Replaces a project's editable fields.
    pub fn update_project(&self, id: Uuid, draft: &ProjectDraft) -> DbResult<Project> {
        draft.validate()?;
        let changed = self.conn.execute(
            "UPDATE projects SET name = ?2, description = ?3, color = ?4, updated_at = ?5, dirty = 1
             WHERE id = ?1",
            params![id.to_string(), draft.name.trim(), draft.description, draft.color, ts(now())],
        )?;
        if changed == 0 {
            return Err(DbError::NotFound("project"));
        }
        self.get_project(id)
    }

    /// Deletes a project. Its tasks move to the Inbox.
    pub fn delete_project(&mut self, id: Uuid) -> DbResult<()> {
        let transaction = self.conn.transaction()?;
        let synced: Option<bool> = transaction
            .query_row(
                "SELECT synced FROM projects WHERE id = ?1",
                [id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(synced) = synced else {
            return Err(DbError::NotFound("project"));
        };
        let stamp = ts(now());
        // Tasks lose their project; mark them so the change is synchronized.
        transaction.execute(
            "UPDATE tasks SET project_id = NULL, updated_at = ?2, dirty = 1 WHERE project_id = ?1",
            params![id.to_string(), stamp],
        )?;
        transaction.execute("DELETE FROM projects WHERE id = ?1", [id.to_string()])?;
        if synced {
            crate::sync::record_tombstone(&transaction, "project", id, &stamp)?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Non-cancelled and completed task counts for every project.
    pub fn project_progress(&self) -> DbResult<HashMap<Uuid, ProjectProgress>> {
        let mut statement = self.conn.prepare(
            "SELECT project_id,
                    SUM(CASE WHEN status != 'cancelled' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN status = 'completed' THEN 1 ELSE 0 END)
             FROM tasks WHERE project_id IS NOT NULL GROUP BY project_id",
        )?;
        let mut rows = statement.query([])?;
        let mut progress = HashMap::new();
        while let Some(row) = rows.next()? {
            let id = parse_uuid("tasks.project_id", &row.get::<_, String>(0)?)?;
            let total: i64 = row.get(1)?;
            let completed: i64 = row.get(2)?;
            progress.insert(
                id,
                ProjectProgress {
                    total: u32::try_from(total).unwrap_or(0),
                    completed: u32::try_from(completed).unwrap_or(0),
                },
            );
        }
        Ok(progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TaskDraft;

    #[test]
    fn project_crud_and_validation() {
        let mut database = Database::open_in_memory().unwrap();
        let project = database
            .create_project(&ProjectDraft::named("  Garden "))
            .unwrap();
        assert_eq!(project.name, "Garden");
        assert_eq!(project.color, DEFAULT_PROJECT_COLOR);

        let mut draft = ProjectDraft::named("Garden 2026");
        draft.description = "Raised beds".into();
        draft.color = "#0F766E".into();
        let updated = database.update_project(project.id, &draft).unwrap();
        assert_eq!(updated.description, "Raised beds");
        assert!(updated.updated_at >= project.updated_at);

        let invalid = ProjectDraft {
            color: "green".into(),
            ..ProjectDraft::named("")
        };
        match database.create_project(&invalid) {
            Err(DbError::Validation(errors)) => assert!(errors.has("name") && errors.has("color")),
            other => panic!("expected validation error, got {other:?}"),
        }

        database.delete_project(project.id).unwrap();
        assert!(matches!(
            database.get_project(project.id),
            Err(DbError::NotFound(_))
        ));
        assert!(matches!(
            database.delete_project(project.id),
            Err(DbError::NotFound(_))
        ));
    }

    #[test]
    fn deleting_a_project_moves_tasks_to_inbox_and_progress_counts() {
        let mut database = Database::open_in_memory().unwrap();
        let project = database
            .create_project(&ProjectDraft::named("Launch"))
            .unwrap();
        let mut draft = TaskDraft::titled("Write copy");
        draft.project_id = Some(project.id);
        let first = database.create_task(&draft).unwrap();
        let second = database
            .create_task(&TaskDraft {
                title: "Ship".into(),
                ..draft.clone()
            })
            .unwrap();
        database.complete_task(second.id).unwrap();
        let mut cancelled = TaskDraft {
            title: "Dropped".into(),
            ..draft
        };
        cancelled.status = softfern_tasks_shared::TaskStatus::Cancelled;
        database.create_task(&cancelled).unwrap();

        let progress = database.project_progress().unwrap()[&project.id];
        assert_eq!((progress.completed, progress.total), (1, 2));

        database.delete_project(project.id).unwrap();
        assert_eq!(database.get_task(first.id).unwrap().project_id, None);
    }
}
